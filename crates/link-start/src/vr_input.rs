//! VR input mapping: Touch controller state to a clamped `MotorIntent`, plus the cosmetic
//! "stop at solid matter" geometry used for rendered hands and head-in-wall comfort.
//!
//! Pure functions with no OpenXR dependency, so they are unit-tested headlessly. `vr.rs` samples
//! the controllers and calls these. Floats here are cosmetic or the player's own effort: the
//! result goes through `MotorIntent::clamped()` before it is signed.

use crate::shell::{fx, v};
use bevy::math::{Vec2, Vec3};
use seed_core::{laws, MotorIntent, PanelState, Perception};

/// Below this tilt the stick is at rest.
pub const DEADZONE: f32 = 0.15;
/// Tilt at which walking reaches its full walking effort.
const WALK_TILT: f32 = 0.5;
/// At or beyond this tilt (or with the stick clicked) the player sprints.
pub const FULL_TILT: f32 = 0.95;
pub const WALK_EFFORT: f32 = 0.5;
pub const SNAP_ANGLE: f32 = std::f32::consts::PI / 6.0; // 30°
const SNAP_FIRE: f32 = 0.7;
const SNAP_REARM: f32 = 0.3;

/// Everything sampled from the controllers in one 60 Hz tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct VrInput {
    pub move_stick: Vec2,
    pub move_click: bool,
    pub jump: bool,
    /// Controller positions in world space; `None` while untracked.
    pub left_hand: Option<Vec3>,
    pub right_hand: Option<Vec3>,
    pub left_grip: f32,
    pub right_grip: f32,
}

/// Walking effort for a stick tilt: zero in the dead zone, ramping to a walk by half tilt,
/// holding a walk, and sprinting at full tilt or when the stick is clicked.
pub fn walk_effort(tilt: f32, click: bool) -> f32 {
    let tilt = if tilt.is_finite() { tilt.min(1.0) } else { 0.0 };
    if click && tilt >= DEADZONE || tilt >= FULL_TILT {
        1.0
    } else if tilt < DEADZONE {
        0.0
    } else {
        WALK_EFFORT * ((tilt - DEADZONE) / (WALK_TILT - DEADZONE)).min(1.0)
    }
}

/// Horizontal walking direction (x, z) for the left stick, relative to where the head faces.
/// Stick +y walks forward, +x strafes right.
pub fn locomotion(stick: Vec2, click: bool, head_forward: Vec3) -> Vec2 {
    let flat = Vec2::new(head_forward.x, head_forward.z).normalize_or_zero();
    let effort = walk_effort(stick.length(), click);
    if flat == Vec2::ZERO || effort == 0.0 {
        return Vec2::ZERO;
    }
    // Right of forward (x, z) on the floor is (-z, x).
    let right = Vec2::new(-flat.y, flat.x);
    (flat * stick.y + right * stick.x).normalize_or_zero() * effort
}

/// 30° comfort snap-turn on the right stick, with hysteresis so one flick turns once.
#[derive(Clone, Copy, Debug)]
pub struct SnapTurn {
    armed: bool,
}

impl Default for SnapTurn {
    fn default() -> Self {
        SnapTurn { armed: true }
    }
}

impl SnapTurn {
    /// Rig yaw change (radians, counter-clockwise from above) for the stick's x this tick.
    pub fn update(&mut self, x: f32) -> f32 {
        if !x.is_finite() {
            return 0.0;
        }
        if self.armed && x.abs() >= SNAP_FIRE {
            self.armed = false;
            // Pushing right turns right: clockwise from above, a negative yaw.
            return -x.signum() * SNAP_ANGLE;
        }
        if x.abs() <= SNAP_REARM {
            self.armed = true;
        }
        0.0
    }
}

fn unit(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn fixed3(p: Vec3) -> seed_core::Vec3 {
    seed_core::Vec3::new(fx(p.x), fx(p.y), fx(p.z))
}

/// The intent this tick's controller state asks for, clamped into the muscle law's range.
/// `body` is the avatar's center; hand targets are relative to it, as the kernel expects.
pub fn intent(input: &VrInput, head_forward: Vec3, body: Vec3) -> MotorIntent {
    let dir = locomotion(input.move_stick, input.move_click, head_forward);
    let hand = |h: Option<Vec3>| {
        h.filter(|p| p.is_finite())
            .map_or(seed_core::Vec3::ZERO, |p| fixed3(p - body))
    };
    MotorIntent {
        locomotion_dir: seed_core::Vec2::new(fx(dir.x), fx(dir.y)),
        jump_effort: fx(if input.jump { 1.0 } else { 0.0 }),
        left_hand_target: hand(input.left_hand),
        right_hand_target: hand(input.right_hand),
        left_grip_effort: fx(unit(input.left_grip)),
        right_grip_effort: fx(unit(input.right_grip)),
    }
    .clamped()
}

/// Solid matter in a perception: static boxes and intact wall panels, as (min, max) corners.
pub fn solid_boxes(p: &Perception) -> Vec<(Vec3, Vec3)> {
    let mut boxes: Vec<(Vec3, Vec3)> = p
        .statics
        .iter()
        .map(|s| (v(s.aabb.min), v(s.aabb.max)))
        .collect();
    for w in &p.walls {
        for i in (0..w.panels.len()).filter(|&i| w.panels[i] == PanelState::Opaque) {
            let a = w.panel_aabb(i);
            boxes.push((v(a.min), v(a.max)));
        }
    }
    boxes
}

/// Parameter in `[0, 1]` where the segment `from -> to` first enters `b`, if it does. A segment
/// that starts inside the box hits at 0.
fn entry(from: Vec3, to: Vec3, (min, max): (Vec3, Vec3)) -> Option<f32> {
    let d = to - from;
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for k in 0..3 {
        if d[k].abs() < 1e-9 {
            if from[k] < min[k] || from[k] > max[k] {
                return None;
            }
        } else {
            let (a, b) = ((min[k] - from[k]) / d[k], (max[k] - from[k]) / d[k]);
            t0 = t0.max(a.min(b));
            t1 = t1.min(a.max(b));
            if t0 > t1 {
                return None;
            }
        }
    }
    Some(t0)
}

/// Move from `from` toward `to` and stop `margin` meters short of the first solid box.
/// Returns the stopping point and whether anything was in the way.
pub fn stop_at_matter(from: Vec3, to: Vec3, boxes: &[(Vec3, Vec3)], margin: f32) -> (Vec3, bool) {
    let hit = boxes
        .iter()
        .filter_map(|&b| entry(from, to, b))
        .fold(None, |m: Option<f32>, t| Some(m.map_or(t, |m| m.min(t))));
    match hit {
        None => (to, false),
        Some(t) => {
            let len = (to - from).length();
            let back = if len > 0.0 { margin / len } else { 0.0 };
            (from + (to - from) * (t - back).max(0.0), true)
        }
    }
}

/// Where the physical hand is: the controller pose, held within arm's reach of the body and
/// stopped flat against solid matter. Returns the point and whether matter stopped it.
pub fn physical_hand(body: Vec3, controller: Vec3, boxes: &[(Vec3, Vec3)]) -> (Vec3, bool) {
    let reach = crate::shell::f(laws::ARM_REACH);
    let wanted = body + (controller - body).clamp_length_max(reach);
    stop_at_matter(body, wanted, boxes, 0.02)
}

#[cfg(test)]
mod tests {
    use super::*;
    use seed_core::Fixed;

    const AHEAD: Vec3 = Vec3::NEG_Z;

    #[test]
    fn stick_tilt_walks_and_full_tilt_or_click_sprints() {
        assert_eq!(walk_effort(0.1, false), 0.0, "dead zone");
        assert_eq!(
            walk_effort(0.1, true),
            0.0,
            "a click in the dead zone does not move"
        );
        assert_eq!(walk_effort(0.7, false), WALK_EFFORT, "partial tilt walks");
        assert!(walk_effort(0.3, false) < WALK_EFFORT && walk_effort(0.3, false) > 0.0);
        assert_eq!(walk_effort(1.0, false), 1.0, "full tilt sprints");
        assert_eq!(walk_effort(0.4, true), 1.0, "thumbstick click sprints");
        assert_eq!(walk_effort(f32::NAN, false), 0.0);
    }

    #[test]
    fn stick_direction_follows_head_yaw() {
        let fwd = locomotion(Vec2::new(0.0, 0.7), false, AHEAD);
        assert!(
            fwd.abs_diff_eq(Vec2::new(0.0, -0.5), 1e-6),
            "partial forward tilt walks ahead: {fwd}"
        );
        let right = locomotion(Vec2::new(1.0, 0.0), false, AHEAD);
        assert!(
            right.abs_diff_eq(Vec2::new(1.0, 0.0), 1e-6),
            "full right tilt sprints right: {right}"
        );
        // Head turned 90° left (facing -x): stick forward walks toward -x.
        let turned = locomotion(Vec2::new(0.0, 1.0), true, Vec3::NEG_X);
        assert!(turned.abs_diff_eq(Vec2::new(-1.0, 0.0), 1e-6), "{turned}");
        // Looking straight down still walks where the head points on the floor; a degenerate
        // head direction walks nowhere.
        assert_eq!(
            locomotion(Vec2::new(0.0, 1.0), false, Vec3::NEG_Y),
            Vec2::ZERO
        );
    }

    #[test]
    fn snap_turn_fires_once_per_flick_and_rearms() {
        let mut s = SnapTurn::default();
        assert_eq!(s.update(0.9), -SNAP_ANGLE, "right flick turns right");
        assert_eq!(s.update(1.0), 0.0, "holding does not keep turning");
        assert_eq!(s.update(0.5), 0.0, "not yet re-armed");
        assert_eq!(s.update(0.1), 0.0);
        assert_eq!(s.update(-0.8), SNAP_ANGLE, "left flick turns left");
        assert_eq!(s.update(f32::NAN), 0.0);
    }

    #[test]
    fn hands_and_grips_are_clamped_into_the_muscle_law() {
        let body = Vec3::new(1.0, 0.9, 1.0);
        let input = VrInput {
            left_hand: Some(body + Vec3::new(0.0, 0.0, -3.0)),
            right_hand: Some(body + Vec3::new(0.3, 0.2, -0.4)),
            left_grip: 1.7,
            right_grip: -0.4,
            jump: true,
            move_stick: Vec2::new(0.0, 1.0),
            ..Default::default()
        };
        let i = intent(&input, AHEAD, body);
        assert!(i.within_muscle_bounds(), "{i:?}");
        assert!(i.left_hand_target.length() <= laws::ARM_REACH * Fixed::from_ratio(1001, 1000));
        assert!(
            i.left_hand_target.length() > laws::ARM_REACH * Fixed::from_ratio(99, 100),
            "clamped, not dropped"
        );
        let right = v(i.right_hand_target);
        assert!(
            right.abs_diff_eq(Vec3::new(0.3, 0.2, -0.4), 1e-5),
            "in-reach hands pass through: {right}"
        );
        assert_eq!(
            (i.left_grip_effort, i.right_grip_effort),
            (Fixed::ONE, Fixed::ZERO)
        );
        assert_eq!(i.jump_effort, Fixed::ONE);
        let untracked = intent(
            &VrInput {
                left_hand: None,
                right_hand: Some(Vec3::NAN),
                ..Default::default()
            },
            AHEAD,
            body,
        );
        assert_eq!(
            (untracked.left_hand_target, untracked.right_hand_target),
            (seed_core::Vec3::ZERO, seed_core::Vec3::ZERO)
        );
    }

    #[test]
    fn hands_stop_flat_against_walls_and_reach_is_limited() {
        // A wall whose near face is at x = 0.5, in front of a body at the origin.
        let wall = [(Vec3::new(0.5, -2.0, -2.0), Vec3::new(1.0, 2.0, 2.0))];
        let (hand, blocked) = physical_hand(Vec3::ZERO, Vec3::new(0.8, 0.0, 0.0), &wall);
        assert!(
            blocked && (hand.x - 0.48).abs() < 1e-4,
            "hand stops at the face: {hand}"
        );
        let (free, blocked) = physical_hand(Vec3::ZERO, Vec3::new(0.0, 0.3, -0.4), &wall);
        assert!(!blocked && free.abs_diff_eq(Vec3::new(0.0, 0.3, -0.4), 1e-6));
        let (far, blocked) = physical_hand(Vec3::ZERO, Vec3::new(0.0, 0.0, -3.0), &wall);
        assert!(
            !blocked && (far.length() - 0.9).abs() < 1e-3,
            "the arm ends at its reach: {far}"
        );
    }

    #[test]
    fn solid_boxes_are_statics_plus_intact_panels() {
        let seed = seed_format::Seed::from_json(crate::LEAF_JSON).unwrap();
        let g = seed_gen::grow(&seed).unwrap();
        let mut u = g.universe;
        let me = seed_core::PlayerId([7; 32]);
        let (cell, pos) = g.anchors["room_a_spawn"];
        u.spawn_avatar(me, cell, pos).unwrap();
        let p = u.perceive(me, None).unwrap();
        let opaque: usize = p
            .walls
            .iter()
            .map(|w| {
                w.panels
                    .iter()
                    .filter(|s| **s == PanelState::Opaque)
                    .count()
            })
            .sum();
        assert_eq!(solid_boxes(&p).len(), p.statics.len() + opaque);
        // Leaning the head from the stem into its back wall is stopped short of the stone.
        let eye = v(p.eye);
        let boxes = solid_boxes(&p);
        let (head, blocked) = stop_at_matter(eye, eye + Vec3::new(-3.0, 0.0, 0.0), &boxes, 0.1);
        assert!(blocked && head.x > eye.x - 3.0 && head.x >= 0.09, "{head}");
    }
}
