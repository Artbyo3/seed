//! seed-gen: pure deterministic generators, `Seed -> WorldImage`. Userspace: the kernel boots the
//! image and never calls a generator.
//!
//! Generators are versioned like laws. `gen/twin-rooms/0`, `gen/leaf/0` and `gen/hall/0` must
//! never change their output; a different layout is a new version.

use seed_core::hash::canonical_bytes;
use seed_core::{
    Aabb, BodyKind, Cell, CellId, MaterialId, PanelState, Prng, StaticBox, Universe, Vec3, Wall,
    WallId,
};
use seed_format::{CellSpan, Seed, SeedError, WorldImage, GEN_HALL, GEN_LEAF, GEN_TWIN_ROOMS};

/// Grow a recipe into the world image the kernel boots.
pub fn grow(seed: &Seed) -> Result<WorldImage, SeedError> {
    seed.validate()?;
    let universe = match seed.generator.as_str() {
        GEN_TWIN_ROOMS => twin_rooms_v0(seed),
        GEN_LEAF => leaf_v0(seed),
        GEN_HALL => hall_v0(seed),
        other => return Err(SeedError(vec![format!("no generator for \"{other}\"")])),
    };
    let anchors = seed
        .anchors
        .iter()
        .map(|a| {
            let pos = Vec3::from_mm(a.pos_mm[0], a.pos_mm[1], a.pos_mm[2]);
            (a.id.clone(), (CellId(a.cell), pos))
        })
        .collect();
    Ok(WorldImage {
        name: seed.name.clone(),
        laws: seed.laws.clone(),
        origin: seed.hash(),
        universe,
        anchors,
    })
}

/// Standing spots for `n` players spread over every room of `seed`'s layout, two abreast down
/// the middle, for swarms and tests that need many players at once.
pub fn spread(seed: &Seed, n: usize) -> Vec<(CellId, Vec3)> {
    let spans = seed.cell_spans();
    (0..n)
        .map(|i| {
            let cell = i % spans.len();
            let slot = (i / spans.len()) as i64;
            let s = spans[cell];
            let x = (s.x0 + 1_500 + slot * 1_300).min(s.x1 - 800);
            let z = if i % 2 == 0 { -500 } else { 500 };
            (CellId(cell as u32), Vec3::from_mm(x, 1_000, z))
        })
        .collect()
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
fn twin_rooms_v0(seed: &Seed) -> Universe {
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
        let span = CellSpan { x0, x1, depth: d };
        let furniture = Furniture {
            beams: p.beams_per_room,
            crates: p.crates_per_room,
            lying_beams: true,
        };
        furnish(&mut cell, seed, span, &[0], &|_, _| false, furniture);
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
    u
}

/// What each leaf wall is made of and which of its panels start open.
#[derive(Clone, Copy)]
enum Opening {
    None,
    /// The middle columns of the bottom half: a doorway you can walk through.
    Doorway,
    /// One panel at chest height: you can see and pass small objects through, not yourself.
    Window,
}

/// Walls from stem to tip: an open doorway, a wooden wall, a concrete wall, a stone wall with a
/// window. Stone at laws/0 strength is beyond any muscle, so the tip stays sealed.
const LEAF_WALLS: [(MaterialId, Opening); 4] = [
    (MaterialId::CONCRETE, Opening::Doorway),
    (MaterialId::WOOD, Opening::None),
    (MaterialId::CONCRETE, Opening::None),
    (MaterialId::STONE, Opening::Window),
];

/// `(beams, crates)` for each leaf room, from stem to tip.
fn leaf_furniture(room: usize, beams: u8, crates: u8) -> (u8, u8) {
    match room {
        0 => (0, 1),
        1 => (beams, crates),
        2 => (0, crates.saturating_add(2)),
        3 => (beams / 2, crates),
        _ => (0, 3),
    }
}

fn panel_open(opening: Opening, rows: u16, cols: u16, i: usize) -> bool {
    let (row, col) = ((i / cols as usize) as u16, (i % cols as usize) as u16);
    match opening {
        Opening::None => false,
        Opening::Doorway => {
            let middle = if cols >= 4 && cols.is_multiple_of(2) {
                [cols / 2 - 1, cols / 2]
            } else {
                [cols / 2, cols / 2]
            };
            row < rows / 2 && middle.contains(&col)
        }
        Opening::Window => row == 1 && col == cols / 2,
    }
}

/// Five rooms in a row shaped like a leaf: stem, base, heart, upper, tip.
fn leaf_v0(seed: &Seed) -> Universe {
    let p = &seed.params;
    let (h, t) = (p.room_height_mm, p.wall_thickness_mm);
    let spans = seed.cell_spans();
    let planes: Vec<i64> = spans.windows(2).map(|s| s[0].x1 + t / 2).collect();
    let seed_hash = seed.hash();
    let mut u = Universe::new();

    for (i, s) in spans.iter().enumerate() {
        let id = CellId(i as u32);
        let mut cell = Cell::new(id, &canonical_bytes(&(seed_hash, id)));
        let hd = s.depth / 2;
        let (first, last) = (i == 0, i + 1 == spans.len());
        // Floors and ceilings reach across the neighbouring walls' thickness.
        let sx0 = if first { s.x0 - SHELL_MM } else { s.x0 - t };
        let sx1 = if last { s.x1 + SHELL_MM } else { s.x1 + t };
        let z_out = hd + SHELL_MM;
        cell.statics = vec![
            slab([sx0, -SHELL_MM, -z_out], [sx1, 0, z_out], MaterialId::STONE),
            slab(
                [sx0, h, -z_out],
                [sx1, h + SHELL_MM, z_out],
                MaterialId::STONE,
            ),
            slab([sx0, 0, -z_out], [sx1, h, -hd], MaterialId::STONE),
            slab([sx0, 0, hd], [sx1, h, z_out], MaterialId::STONE),
        ];
        if first {
            cell.statics.push(slab(
                [s.x0 - SHELL_MM, 0, -hd],
                [s.x0, h, hd],
                MaterialId::STONE,
            ));
        }
        if last {
            cell.statics.push(slab(
                [s.x1, 0, -hd],
                [s.x1 + SHELL_MM, h, hd],
                MaterialId::STONE,
            ));
        }
        // Where this room is wider than its neighbour, stone closes the gap beside their wall.
        let neighbours = [
            (i > 0).then(|| (planes[i - 1], spans[i - 1].depth)),
            (!last).then(|| (planes[i], spans[i + 1].depth)),
        ];
        for (plane, nd) in neighbours.into_iter().flatten() {
            if s.depth > nd {
                let (a, b) = (plane - t / 2, plane + t / 2);
                cell.statics
                    .push(slab([a, 0, nd / 2], [b, h, hd], MaterialId::STONE));
                cell.statics
                    .push(slab([a, 0, -hd], [b, h, -nd / 2], MaterialId::STONE));
            }
        }

        let mut reserved: Vec<(i64, i64)> = Vec::new();
        if i == 2 || last {
            // A tower of three wooden crates: one to knock over in the heart, one at the far end
            // of the sealed tip to glimpse through the window.
            let (x, z) = if last {
                (s.x1 - 900, -s.depth / 4)
            } else {
                ((s.x0 + s.x1) / 2 + 1_500, hd / 2)
            };
            for level in 0..3 {
                cell.spawn(
                    BodyKind::Prop,
                    MaterialId::WOOD,
                    25_000,
                    Vec3::from_mm(300, 300, 300),
                    Vec3::from_mm(x, 302 + level * 604, z),
                    Vec3::ZERO,
                );
            }
            reserved.push((x, z));
        }
        if i == 1 {
            // A battering ram lying along x beside the walking lane, aimed at the wooden wall.
            let (x, z) = ((s.x0 + s.x1) / 2, -hd + 900);
            cell.spawn(
                BodyKind::Prop,
                MaterialId::WOOD,
                67_200,
                Vec3::from_mm(1_400, 100, 100),
                Vec3::from_mm(x, 102, z),
                Vec3::ZERO,
            );
            reserved.push((x - 1_000, z));
            reserved.push((x + 1_000, z));
        }
        // Rooms you walk through keep a clear lane down the middle, doorway to window.
        let lane = !last;
        let keep_clear = |x: i64, z: i64| {
            (lane && z.abs() < 1_300)
                || reserved
                    .iter()
                    .any(|&(rx, rz)| (rx - x).abs() < 1_500 && (rz - z).abs() < 1_500)
        };
        let (beams, crates) = leaf_furniture(i, p.beams_per_room, p.crates_per_room);
        furnish(
            &mut cell,
            seed,
            *s,
            &planes,
            &keep_clear,
            Furniture {
                beams,
                crates,
                lying_beams: false,
            },
        );
        u.cells.insert(id, cell);
    }

    let (cols, rows) = (p.wall_grid[0], p.wall_grid[1]);
    for (w, &x_mm) in planes.iter().enumerate() {
        let (material, opening) = LEAF_WALLS[w];
        let half = spans[w].depth.min(spans[w + 1].depth) / 2;
        let panels = (0..rows as usize * cols as usize)
            .map(|k| {
                if panel_open(opening, rows, cols, k) {
                    PanelState::Open
                } else {
                    PanelState::Opaque
                }
            })
            .collect();
        u.walls.insert(
            WallId(w as u32),
            Wall {
                id: WallId(w as u32),
                neg_cell: CellId(w as u32),
                pos_cell: CellId(w as u32 + 1),
                x_mm,
                thickness_mm: t,
                y0_mm: 0,
                y1_mm: h,
                z0_mm: -half,
                z1_mm: half,
                rows,
                cols,
                material,
                panels,
            },
        );
    }
    u
}

/// The hall's walls repeat this cycle from west to east: a doorway to walk through, then wood
/// and concrete that a sprinting body can break.
const HALL_WALLS: [(MaterialId, Opening); 3] = [
    (MaterialId::CONCRETE, Opening::Doorway),
    (MaterialId::WOOD, Opening::None),
    (MaterialId::CONCRETE, Opening::None),
];

/// Twelve equal rooms in a row: a long hall for many players and many Fabric nodes.
fn hall_v0(seed: &Seed) -> Universe {
    let p = &seed.params;
    let (h, t) = (p.room_height_mm, p.wall_thickness_mm);
    let spans = seed.cell_spans();
    let planes: Vec<i64> = spans.windows(2).map(|s| s[0].x1 + t / 2).collect();
    let seed_hash = seed.hash();
    let mut u = Universe::new();

    for (i, s) in spans.iter().enumerate() {
        let id = CellId(i as u32);
        let mut cell = Cell::new(id, &canonical_bytes(&(seed_hash, id)));
        let hd = s.depth / 2;
        let (first, last) = (i == 0, i + 1 == spans.len());
        let sx0 = if first { s.x0 - SHELL_MM } else { s.x0 - t };
        let sx1 = if last { s.x1 + SHELL_MM } else { s.x1 + t };
        let z_out = hd + SHELL_MM;
        cell.statics = vec![
            slab([sx0, -SHELL_MM, -z_out], [sx1, 0, z_out], MaterialId::STONE),
            slab(
                [sx0, h, -z_out],
                [sx1, h + SHELL_MM, z_out],
                MaterialId::STONE,
            ),
            slab([sx0, 0, -z_out], [sx1, h, -hd], MaterialId::STONE),
            slab([sx0, 0, hd], [sx1, h, z_out], MaterialId::STONE),
        ];
        if first {
            cell.statics.push(slab(
                [s.x0 - SHELL_MM, 0, -hd],
                [s.x0, h, hd],
                MaterialId::STONE,
            ));
        }
        if last {
            cell.statics.push(slab(
                [s.x1, 0, -hd],
                [s.x1 + SHELL_MM, h, hd],
                MaterialId::STONE,
            ));
        }
        // A clear lane down the middle, doorway to doorway.
        furnish(
            &mut cell,
            seed,
            *s,
            &planes,
            &|_, z| z.abs() < 1_300,
            Furniture {
                beams: p.beams_per_room,
                crates: p.crates_per_room,
                lying_beams: false,
            },
        );
        u.cells.insert(id, cell);
    }

    let (cols, rows) = (p.wall_grid[0], p.wall_grid[1]);
    for (w, &x_mm) in planes.iter().enumerate() {
        let (material, opening) = HALL_WALLS[w % HALL_WALLS.len()];
        let half = spans[w].depth / 2;
        u.walls.insert(
            WallId(w as u32),
            Wall {
                id: WallId(w as u32),
                neg_cell: CellId(w as u32),
                pos_cell: CellId(w as u32 + 1),
                x_mm,
                thickness_mm: t,
                y0_mm: 0,
                y1_mm: h,
                z0_mm: -half,
                z1_mm: half,
                rows,
                cols,
                material,
                panels: (0..rows as usize * cols as usize)
                    .map(|k| {
                        if panel_open(opening, rows, cols, k) {
                            PanelState::Open
                        } else {
                            PanelState::Opaque
                        }
                    })
                    .collect(),
            },
        );
    }
    u
}

struct Furniture {
    beams: u8,
    crates: u8,
    /// Alternate standing posts with beams lying along z. A lying beam is 2.8 m long, longer
    /// than a slot, so a layout that must start at rest uses posts only.
    lying_beams: bool,
}

/// Place beams and crates on a coarse floor grid, chosen by the cell PRNG. Slots next to walls,
/// next to spawn anchors, and where `keep_clear(x, z)` holds stay empty.
fn furnish(
    cell: &mut Cell,
    seed: &Seed,
    span: CellSpan,
    walls: &[i64],
    keep_clear: &dyn Fn(i64, i64) -> bool,
    furniture: Furniture,
) {
    let p = &seed.params;
    const SLOT: i64 = 1_000;
    let hd = span.depth / 2;
    let mut slots: Vec<(i64, i64)> = Vec::new();
    let mut x = span.x0 + SLOT;
    while x + SLOT <= span.x1 {
        let mut z = -hd + SLOT;
        while z + SLOT <= hd {
            let near_wall = walls
                .iter()
                .any(|w| (x - w).abs() < p.wall_thickness_mm / 2 + 1_200);
            let near_anchor = seed
                .anchors
                .iter()
                .any(|a| (a.pos_mm[0] - x).abs() < 1_500 && (a.pos_mm[2] - z).abs() < 1_500);
            if !near_wall && !near_anchor && !keep_clear(x, z) {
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

    for i in 0..furniture.beams {
        let Some((x, z)) = take(&mut rng) else { break };
        // Alternate standing support posts and long beams lying along z (good battering rams).
        let (half, mass_g) = if i % 2 == 0 || !furniture.lying_beams {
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
    for i in 0..furniture.crates {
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
