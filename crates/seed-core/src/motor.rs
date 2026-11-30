//! Law 1: a player's only input is bounded muscle effort on their avatar body.
//!
//! No position is ever set from outside. Legs push only against ground under the feet, hands
//! touch only matter within arm's reach in the same cell, and every force has an equal and
//! opposite reaction on the avatar.

use crate::laws;
use crate::world::{Body, Cell};
use crate::{Fixed, Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// The physical part of a motor frame. Every field is clamped before use, so any value is safe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MotorIntent {
    /// Desired horizontal direction on the x-z plane. Length is effort: 0.5 walks, 1.0 sprints.
    pub locomotion_dir: Vec2,
    /// 0..1
    pub jump_effort: Fixed,
    /// Hand targets relative to the avatar's center, clamped to the arm-reach sphere.
    pub left_hand_target: Vec3,
    pub right_hand_target: Vec3,
    /// 0..1. Zero shoves whatever the hand touches; above zero holds it near the hand.
    pub left_grip_effort: Fixed,
    pub right_grip_effort: Fixed,
}

impl MotorIntent {
    /// The same effort, clamped into the muscle law's range. Honest clients sign this, so the
    /// Fabric never sees an out-of-range frame from them.
    pub fn clamped(self) -> Self {
        MotorIntent {
            locomotion_dir: self.locomotion_dir.clamp_unit(),
            jump_effort: unit(self.jump_effort),
            left_hand_target: self.left_hand_target.clamp_length(laws::ARM_REACH),
            right_hand_target: self.right_hand_target.clamp_length(laws::ARM_REACH),
            left_grip_effort: unit(self.left_grip_effort),
            right_grip_effort: unit(self.right_grip_effort),
        }
    }

    /// Every effort is inside the muscle law's range, with 1% slack for fixed-point rounding.
    /// The kernel clamps anything else anyway; a frame outside this marks a tampered client.
    pub fn within_muscle_bounds(&self) -> bool {
        let slack = Fixed::from_ratio(101, 100);
        let is_unit = |x: Fixed| x >= Fixed::ZERO && x <= Fixed::ONE;
        self.locomotion_dir.length() <= slack
            && is_unit(self.jump_effort)
            && is_unit(self.left_grip_effort)
            && is_unit(self.right_grip_effort)
            && self.left_hand_target.length() <= laws::ARM_REACH * slack
            && self.right_hand_target.length() <= laws::ARM_REACH * slack
    }
}

fn unit(v: Fixed) -> Fixed {
    v.clamp(Fixed::ZERO, Fixed::ONE)
}

/// Spring stiffness (1/s²) and damping (1/s) of a gripping hand.
const GRIP_STIFFNESS: Fixed = Fixed::from_int(400);
const GRIP_DAMPING: Fixed = Fixed::from_int(40);

/// Apply `intent` to the avatar at `avatar_idx` in `cell` as forces for one tick.
pub fn apply_intent(cell: &mut Cell, avatar_idx: usize, intent: &MotorIntent) {
    let dt = laws::DT;
    let avatar = &mut cell.bodies[avatar_idx];
    let mass = avatar.mass_kg();

    if avatar.supported {
        // Legs: drive horizontal velocity toward the target with bounded force.
        let dir = intent.locomotion_dir.clamp_unit();
        let target = Vec3::new(dir.x, Fixed::ZERO, dir.y).scale(laws::MAX_WALK_SPEED);
        let mut dv = target - Vec3::new(avatar.vel.x, Fixed::ZERO, avatar.vel.z);
        dv = dv.clamp_length(laws::MAX_WALK_FORCE * dt / mass);
        avatar.vel += dv;
        let jump = unit(intent.jump_effort);
        if jump.is_positive() {
            avatar.vel.y += laws::MAX_JUMP_IMPULSE * jump / mass;
        }
    }

    let center = avatar.pos;
    for (target, grip) in [
        (intent.left_hand_target, intent.left_grip_effort),
        (intent.right_hand_target, intent.right_grip_effort),
    ] {
        let reach = target.clamp_length(laws::ARM_REACH);
        let hand = center + reach;
        let Some(j) = cell
            .bodies
            .iter()
            .position(|b| b.id != cell.bodies[avatar_idx].id && b.aabb().contains(hand))
        else {
            continue;
        };
        let grip = unit(grip);
        let force = if grip.is_positive() {
            let (held, me) = (&cell.bodies[j], &cell.bodies[avatar_idx]);
            let spring =
                (hand - held.pos).scale(GRIP_STIFFNESS) - (held.vel - me.vel).scale(GRIP_DAMPING);
            spring
                .scale(held.mass_kg())
                .clamp_length(laws::MAX_HAND_FORCE * grip)
        } else {
            let len = reach.length();
            if len == Fixed::ZERO {
                continue;
            }
            reach.scale(laws::MAX_HAND_FORCE / len)
        };
        let impulse = force.scale(dt);
        push(&mut cell.bodies[j], impulse);
        push(&mut cell.bodies[avatar_idx], -impulse);
    }
}

fn push(b: &mut Body, impulse: Vec3) {
    b.wake();
    b.vel += impulse.scale(Fixed::ONE / b.mass_kg());
}
