//! M2 headless acceptance: muscle-driven avatars, walls that stop walkers, sprint fracture, and
//! a recorded MotorFrame log that replays to the exact same state.

use seed_chain::{apply_tick, MotorLog, MotorSigner, TickInput};
use seed_core::{BodyKind, CellId, Fixed, MotorIntent, PanelState, Universe, Vec2, Vec3, WallId};
use seed_crypto::Keypair;

const TWIN: &str = include_str!("../../../seeds/twin_rooms_v0.json");

fn grow() -> (Universe, Vec3) {
    let g = seed_gen::grow(&seed_format::Seed::from_json(TWIN).unwrap()).unwrap();
    let (_, spawn) = g.anchors["room_a_spawn"];
    (g.universe, spawn)
}

fn toward_wall(effort_milli: i64) -> MotorIntent {
    MotorIntent {
        locomotion_dir: Vec2::new(Fixed::from_milli(effort_milli), Fixed::ZERO),
        ..Default::default()
    }
}

/// Run a live session where player A spawns and follows `script(tick)`, logging every input.
fn session(ticks: u64, script: impl Fn(u64) -> MotorIntent) -> (Universe, MotorLog) {
    let (mut u, spawn) = grow();
    let mut signer = MotorSigner::new(Keypair::from_seed(&[1; 32]), 42);
    let mut log = MotorLog {
        seed_json: TWIN.into(),
        inputs: vec![],
    };
    for t in 1..=ticks {
        let mut input = TickInput {
            tick: t,
            ..Default::default()
        };
        if t == 1 {
            input.spawns.push(signer.spawn(CellId(0), spawn));
        } else {
            input.frames.push(signer.frame(t, script(t)));
        }
        apply_tick(&mut u, &input);
        log.inputs.push(input);
    }
    (u, log)
}

fn avatar(u: &Universe) -> (CellId, seed_core::Body) {
    let (c, b) = u
        .cells
        .values()
        .find_map(|c| {
            c.bodies
                .iter()
                .find(|b| matches!(b.kind, BodyKind::Avatar(_)))
                .map(|b| (c.id, b.clone()))
        })
        .unwrap();
    (c, b)
}

#[test]
fn walking_into_intact_concrete_stops_at_the_wall() {
    let (u, _) = session(600, |_| toward_wall(500));
    assert!(
        u.walls[&WallId(0)]
            .panels
            .iter()
            .all(|p| *p == PanelState::Opaque),
        "walking pace must not break concrete"
    );
    let (cell, me) = avatar(&u);
    assert_eq!(cell, CellId(0));
    let face = Fixed::from_milli(-200) - me.half.x;
    assert!(
        me.pos.x <= face && me.pos.x > face - Fixed::from_milli(20),
        "pressed against the wall face, got {}",
        me.pos.x
    );
}

#[test]
fn sprinting_into_the_wall_breaks_a_panel() {
    let (u, _) = session(300, |_| toward_wall(1_000));
    let open = u.walls[&WallId(0)]
        .panels
        .iter()
        .filter(|p| **p == PanelState::Open)
        .count();
    assert!(
        open >= 1,
        "an 80 kg sprint at 6 m/s is 480 N·s, over concrete's 300 N·s"
    );
}

#[test]
fn no_air_control_and_no_double_jump() {
    let (u, _) = session(40, |t| {
        if t < 30 {
            MotorIntent::default()
        } else {
            MotorIntent {
                jump_effort: Fixed::ONE,
                locomotion_dir: Vec2::new(Fixed::ONE, Fixed::ZERO),
                ..Default::default()
            }
        }
    });
    let (_, me) = avatar(&u);
    // One jump impulse (320 N·s / 80 kg = 4 m/s) minus gravity; never more, however hard we try.
    assert!(me.vel.y <= Fixed::from_int(4), "vy {}", me.vel.y);
    assert!(
        me.pos.y < Fixed::from_milli(900 + 900),
        "cannot climb the air"
    );
}

#[test]
fn motor_log_replays_headlessly_to_identical_state() {
    let script = |t: u64| match t {
        0..=200 => toward_wall(1_000),
        201..=260 => MotorIntent::default(),
        _ => toward_wall(700),
    };
    let (live, log) = session(900, script);
    let restored = MotorLog::from_bytes(&log.to_bytes()).unwrap();
    let world = seed_gen::grow(&seed_format::Seed::from_json(TWIN).unwrap()).unwrap();
    let replayed = restored.replay(&world).unwrap();
    assert_eq!(replayed.state_root(), live.state_root());
    assert_eq!(replayed, live, "every debris position identical");
    let debris = live
        .cells
        .values()
        .flat_map(|c| &c.bodies)
        .filter(|b| matches!(b.kind, BodyKind::Debris { .. }))
        .count();
    assert!(debris > 0, "the run must have broken the wall");
}
