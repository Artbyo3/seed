//! Cross-platform determinism & desync forensics suite.
//!
//! Each scenario is a pure function of its inputs. CI runs `determinism-report` on x86_64 and
//! aarch64 and compares the printed roots against `golden.txt`.

use seed_core::{Aabb, BodyKind, Cell, CellId, MaterialId, StaticBox, Universe, Vec3};

/// M0: four stacks of three boxes plus one box dropped from height, on a stone floor.
pub fn stacked_boxes() -> Universe {
    let mut u = Universe::new();
    let mut cell = Cell::new(CellId(0), b"m0 stacked boxes");
    cell.statics.push(StaticBox {
        aabb: Aabb {
            min: Vec3::from_mm(-10_000, -500, -10_000),
            max: Vec3::from_mm(10_000, 0, 10_000),
        },
        material: MaterialId::STONE,
    });
    let half = Vec3::from_mm(250, 250, 250);
    for stack in 0..4i64 {
        for level in 0..3i64 {
            // Slight offsets so the stacks are not perfectly aligned.
            let pos = Vec3::from_mm(
                stack * 1_200 + level * 37,
                260 + level * 510,
                stack * 91 - level * 23,
            );
            let material = if stack % 2 == 0 {
                MaterialId::WOOD
            } else {
                MaterialId::STONE
            };
            let mass_g = if stack % 2 == 0 { 75_000 } else { 325_000 };
            cell.spawn(BodyKind::Prop, material, mass_g, half, pos, Vec3::ZERO);
        }
    }
    cell.spawn(
        BodyKind::Prop,
        MaterialId::IRON,
        40_000,
        Vec3::from_mm(150, 150, 150),
        Vec3::from_mm(1_250, 4_000, 120),
        Vec3::from_mm(-300, 0, 150),
    );
    u.cells.insert(cell.id, cell);
    u
}

pub const TWIN_ROOMS_JSON: &str = include_str!("../../../seeds/twin_rooms_v0.json");

/// M1: the twin-rooms seed grown into its cell graph.
pub fn twin_rooms() -> Universe {
    let seed = seed_format::Seed::from_json(TWIN_ROOMS_JSON).expect("example seed is valid");
    seed_gen::grow(&seed).expect("example seed grows").universe
}

/// M1: an iron block thrown at the wall in the twin rooms, fracturing a panel into debris.
pub fn twin_rooms_smash() -> Universe {
    let mut u = twin_rooms();
    let c0 = u.cells.get_mut(&CellId(0)).unwrap();
    c0.spawn(
        BodyKind::Prop,
        MaterialId::IRON,
        108_800,
        Vec3::from_mm(120, 120, 120),
        Vec3::from_mm(-1_500, 1_500, 500),
        Vec3::from_mm(15_000, 2_000, 0),
    );
    u
}

pub const LEAF_JSON: &str = include_str!("../../../seeds/leaf_v0.json");

/// The Leaf demo world, grown: stem, base, heart, upper, tip.
pub fn leaf() -> seed_format::WorldImage {
    let seed = seed_format::Seed::from_json(LEAF_JSON).expect("leaf seed is valid");
    seed_gen::grow(&seed).expect("leaf seed grows")
}

pub const LEAF_A: seed_core::PlayerId = seed_core::PlayerId([0xA; 32]);
pub const LEAF_B: seed_core::PlayerId = seed_core::PlayerId([0xB; 32]);

/// Player A's scripted walk through the leaf at tick `t`: walk through the stem's doorway into
/// the base, walk into the wooden wall (it holds), back off, then sprint through it.
pub fn leaf_script(t: u64) -> seed_core::MotorIntent {
    let x = match t {
        0..=399 => 500,
        400..=459 => -500,
        _ => 1_000,
    };
    seed_core::MotorIntent {
        locomotion_dir: seed_core::Vec2::new(
            seed_core::Fixed::from_milli(x),
            seed_core::Fixed::ZERO,
        ),
        ..Default::default()
    }
}

/// Grow the leaf, spawn A in the stem and B in the heart, and run `ticks` of A's script.
/// `observe` sees the universe after every tick.
pub fn leaf_tour(ticks: u64, mut observe: impl FnMut(&Universe)) -> Universe {
    let g = leaf();
    let mut u = g.universe;
    for (player, anchor) in [(LEAF_A, "room_a_spawn"), (LEAF_B, "room_b_spawn")] {
        let (cell, pos) = g.anchors[anchor];
        u.spawn_avatar(player, cell, pos);
    }
    for t in 1..=ticks {
        let intents = std::collections::BTreeMap::from([(LEAF_A, leaf_script(t))]);
        let _ = u.step(&intents);
        observe(&u);
    }
    u
}

pub fn run(mut u: Universe, ticks: u64) -> Universe {
    for _ in 0..ticks {
        let _ = u.step(&Default::default());
    }
    u
}

/// Human-readable report: state root then one line per entity hash.
pub fn report(u: &Universe) -> String {
    let mut out = format!("tick {} state_root {}\n", u.tick, u.state_root());
    for (cid, cell) in &u.cells {
        out += &format!("cell {} root {}\n", cid.0, u.cell_root(*cid));
        for (id, h) in cell.entity_hashes() {
            out += &format!("  {id} {h}\n");
        }
    }
    out
}

pub fn golden(name: &str) -> Option<String> {
    include_str!("../golden.txt").lines().find_map(|l| {
        l.strip_prefix(name)
            .and_then(|r| r.strip_prefix(' '))
            .map(str::to_string)
    })
}
