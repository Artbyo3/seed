//! seed-gen: pure deterministic generators, `Seed -> Universe`.
//!
//! Generators are versioned like laws. `gen/twin-rooms/0` must never change its output; a
//! different layout is `gen/twin-rooms/1`.

use seed_core::hash::canonical_bytes;
use seed_core::{
    Aabb, BodyKind, Cell, CellId, MaterialId, PanelState, Prng, StaticBox, Universe, Vec3, Wall,
    WallId,
};
use seed_format::{Seed, SeedError, GEN_TWIN_ROOMS};
use std::collections::BTreeMap;

/// A grown world: canonical state plus named spawn anchors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grown {
    pub universe: Universe,
    pub anchors: BTreeMap<String, (CellId, Vec3)>,
}

pub fn grow(seed: &Seed) -> Result<Grown, SeedError> {
    seed.validate()?;
    match seed.generator.as_str() {
        GEN_TWIN_ROOMS => Ok(twin_rooms_v0(seed)),
        other => Err(SeedError(vec![format!("no generator for \"{other}\"")])),
    }
}

/// Envelope (outer walls, floor, ceiling) thickness.
const SHELL_MM: i64 = 500;

fn slab(min: [i64; 3], max: [i64; 3], material: MaterialId) -> StaticBox {
    StaticBox {
        aabb: Aabb {
            min: Vec3::from_mm(min[0], min[1], min[2]),
            max: Vec3::from_mm(max[0], max[1], max[2]),
        },
        material,
    }
}

/// Two rooms along x, split by a destructible concrete wall on `x = 0`.
fn twin_rooms_v0(seed: &Seed) -> Grown {
    let p = &seed.params;
    let (w, d, h, t) = (
        p.room_width_mm,
        p.room_depth_mm,
        p.room_height_mm,
        p.wall_thickness_mm,
    );
    let (ht, hd) = (t / 2, d / 2);
    let seed_hash = seed.hash();
    let mut u = Universe::new();

    for side in [-1i64, 1] {
        let id = CellId(if side < 0 { 0 } else { 1 });
        let mut cell = Cell::new(id, &canonical_bytes(&(seed_hash, id)));
        // Interior x span of this room, plus the half of the dividing wall on this side.
        let (inner, outer) = (side * ht, side * (ht + w));
        let (x0, x1) = (inner.min(outer), inner.max(outer));
        let (sx0, sx1) = (
            (x0 - SHELL_MM).min(-side * ht),
            (x1 + SHELL_MM).max(-side * ht),
        );
        cell.statics = vec![
            slab(
                [sx0, -SHELL_MM, -hd - SHELL_MM],
                [sx1, 0, hd + SHELL_MM],
                MaterialId::STONE,
            ),
            slab(
                [sx0, h, -hd - SHELL_MM],
                [sx1, h + SHELL_MM, hd + SHELL_MM],
                MaterialId::STONE,
            ),
            slab([sx0, 0, -hd - SHELL_MM], [sx1, h, -hd], MaterialId::STONE),
            slab([sx0, 0, hd], [sx1, h, hd + SHELL_MM], MaterialId::STONE),
            if side < 0 {
                slab([x0 - SHELL_MM, 0, -hd], [x0, h, hd], MaterialId::STONE)
            } else {
                slab([x1, 0, -hd], [x1 + SHELL_MM, h, hd], MaterialId::STONE)
            },
        ];
        furnish(&mut cell, seed, x0, x1);
        u.cells.insert(id, cell);
    }

    let (cols, rows) = (p.wall_grid[0], p.wall_grid[1]);
    u.walls.insert(
        WallId(0),
        Wall {
            id: WallId(0),
            neg_cell: CellId(0),
            pos_cell: CellId(1),
            x_mm: 0,
            thickness_mm: t,
            y0_mm: 0,
            y1_mm: h,
            z0_mm: -hd,
            z1_mm: hd,
            rows,
            cols,
            material: MaterialId::CONCRETE,
            panels: vec![PanelState::Opaque; rows as usize * cols as usize],
        },
    );

    let anchors = seed
        .anchors
        .iter()
        .map(|a| {
            (
                a.id.clone(),
                (
                    CellId(a.cell),
                    Vec3::from_mm(a.pos_mm[0], a.pos_mm[1], a.pos_mm[2]),
                ),
            )
        })
        .collect();
    Grown {
        universe: u,
        anchors,
    }
}

/// Place beams and crates on a coarse floor grid, never overlapping, chosen by the cell PRNG.
/// Slots next to the dividing wall and the spawn anchors are kept clear.
fn furnish(cell: &mut Cell, seed: &Seed, x0: i64, x1: i64) {
    let p = &seed.params;
    const SLOT: i64 = 1_000;
    let hd = p.room_depth_mm / 2;
    let mut slots: Vec<(i64, i64)> = Vec::new();
    let mut x = x0 + SLOT;
    while x + SLOT <= x1 {
        let mut z = -hd + SLOT;
        while z + SLOT <= hd {
            let near_wall = x.abs() < p.wall_thickness_mm / 2 + 1_200;
            let near_anchor = seed
                .anchors
                .iter()
                .any(|a| (a.pos_mm[0] - x).abs() < 1_500 && (a.pos_mm[2] - z).abs() < 1_500);
            if !near_wall && !near_anchor {
                slots.push((x, z));
            }
            z += SLOT;
        }
        x += SLOT;
    }
    let mut rng = Prng::new(&canonical_bytes(&("furnish", cell.id, seed.rng_seed)));
    let mut take = |rng: &mut Prng| {
        (!slots.is_empty()).then(|| slots.remove(rng.below(slots.len() as u64) as usize))
    };

    for i in 0..p.beams_per_room {
        let Some((x, z)) = take(&mut rng) else { break };
        // Alternate standing support posts and long beams lying along z (good battering rams).
        let (half, mass_g) = if i % 2 == 0 {
            ([100, 1_400, 100], 67_200)
        } else {
            ([100, 100, 1_400], 67_200)
        };
        let pos = Vec3::from_mm(x, half[1] + 2, z);
        cell.spawn(
            BodyKind::Prop,
            MaterialId::WOOD,
            mass_g,
            Vec3::from_mm(half[0], half[1], half[2]),
            pos,
            Vec3::ZERO,
        );
    }
    for i in 0..p.crates_per_room {
        let Some((x, z)) = take(&mut rng) else { break };
        let (material, half, mass_g) = match i % 3 {
            0 => (MaterialId::WOOD, 300, 25_000),
            1 => (MaterialId::STONE, 200, 166_400),
            _ => (MaterialId::IRON, 120, 108_800),
        };
        cell.spawn(
            BodyKind::Prop,
            material,
            mass_g,
            Vec3::from_mm(half, half, half),
            Vec3::from_mm(x, half + 2, z),
            Vec3::ZERO,
        );
    }
}
