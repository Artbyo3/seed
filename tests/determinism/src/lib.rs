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
