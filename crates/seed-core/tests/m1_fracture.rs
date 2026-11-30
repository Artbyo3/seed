//! M1 kernel acceptance: mass-conserving panel fracture opens an exact portal, fracture depth
//! and body-count gas limits hold, and bodies cross open portals atomically.

use seed_core::fracture::{fracture_body, FractureEvent};
use seed_core::laws::{MAX_DYNAMIC_BODIES_PER_CELL, MAX_FRACTURE_DEPTH};
use seed_core::*;

fn floor(cell: &mut Cell) {
    cell.statics.push(StaticBox {
        aabb: Aabb {
            min: Vec3::from_mm(-20_000, -500, -20_000),
            max: Vec3::from_mm(20_000, 0, 20_000),
        },
        material: MaterialId::STONE,
    });
}

/// Two cells split by a one-panel concrete wall of ~10 kg (350 x 100 x 119 mm).
fn ten_kg_wall() -> Universe {
    let mut u = Universe::new();
    for id in [CellId(0), CellId(1)] {
        let mut c = Cell::new(id, &[id.0 as u8]);
        floor(&mut c);
        u.cells.insert(id, c);
    }
    u.walls.insert(
        WallId(0),
        Wall {
            id: WallId(0),
            neg_cell: CellId(0),
            pos_cell: CellId(1),
            x_mm: 0,
            thickness_mm: 350,
            y0_mm: 0,
            y1_mm: 100,
            z0_mm: -60,
            z1_mm: 59,
            rows: 1,
            cols: 1,
            material: MaterialId::CONCRETE,
            panels: vec![PanelState::Opaque],
        },
    );
    u
}

fn fire_iron_block(u: &mut Universe, speed_mm_s: i64) -> EntityId {
    let c0 = u.cells.get_mut(&CellId(0)).unwrap();
    c0.spawn(
        BodyKind::Prop,
        MaterialId::IRON,
        20_000,
        Vec3::from_mm(40, 40, 40),
        Vec3::from_mm(-600, 41, 0),
        Vec3::from_mm(speed_mm_s, 0, 0),
    )
}

#[test]
fn ten_kg_panel_fractures_into_exact_portal_and_conserves_mass() {
    let mut u = ten_kg_wall();
    let panel_g = u.walls[&WallId(0)].panel_mass_g(0);
    assert_eq!(panel_g, 9_996);
    fire_iron_block(&mut u, 20_000);
    let before = u.total_accounted_mass_g();

    let mut fractured = None;
    for _ in 0..30 {
        if let Some(f) = u.step(&Default::default()).fractures.into_iter().next() {
            fractured = Some(f);
            break;
        }
    }
    let Some(FractureEvent::Panel { fragments, .. }) = fractured else {
        panic!("panel never fractured")
    };

    let wall = &u.walls[&WallId(0)];
    assert_eq!(wall.panels[0], PanelState::Open);
    assert_eq!(
        wall.open_rects().collect::<Vec<_>>(),
        vec![(
            0,
            IntRect {
                z0: -60,
                y0: 0,
                z1: 59,
                y1: 100
            }
        )]
    );

    let debris_g: u64 = fragments.iter().map(|id| u.body(*id).unwrap().mass_g).sum();
    let dust_g: u64 = u.cells.values().map(|c| c.dust_g).sum();
    assert!(debris_g <= panel_g);
    assert_eq!(
        debris_g + dust_g,
        panel_g,
        "panel mass must be fully accounted"
    );
    assert_eq!(u.total_accounted_mass_g(), before + panel_g);
    assert!(fragments
        .iter()
        .all(|id| u.body(*id).unwrap().kind == BodyKind::Debris { depth: 1 }));
}

#[test]
fn walking_speed_does_not_break_the_wall_and_body_cannot_pass() {
    let mut u = ten_kg_wall();
    let id = fire_iron_block(&mut u, 10_000); // 200 N·s, under the 300 N·s threshold
    for _ in 0..120 {
        assert!(u.step(&Default::default()).fractures.is_empty());
    }
    assert_eq!(u.walls[&WallId(0)].panels[0], PanelState::Opaque);
    assert_eq!(u.locate(id), Some(CellId(0)));
    assert!(u.body(id).unwrap().pos.x < Fixed::ZERO);
}

#[test]
fn body_crosses_open_portal_atomically() {
    let mut u = ten_kg_wall();
    let id = fire_iron_block(&mut u, 20_000);
    let mut transfers = Vec::new();
    let mut nudged = false;
    for t in 0..240 {
        transfers.extend(
            u.step(&Default::default())
                .transfers
                .into_iter()
                .filter(|t| t.entity.id == id),
        );
        let owners = u.cells.values().filter(|c| c.body(id).is_some()).count();
        assert_eq!(
            owners, 1,
            "entity must live in exactly one cell at tick {}",
            u.tick
        );
        // The hit is inelastic, so the block stops at the broken panel. Give it a shove through.
        if t == 60 && transfers.is_empty() {
            nudged = true;
            let b = u.cells.get_mut(&CellId(0)).unwrap().body_mut(id).unwrap();
            b.wake();
            b.vel = Vec3::from_mm(3_000, 0, 0);
        }
    }
    assert_eq!(transfers.len(), 1, "exactly one handoff (nudged: {nudged})");
    assert_eq!(
        (transfers[0].from_cell, transfers[0].to_cell),
        (CellId(0), CellId(1))
    );
    assert_eq!(u.locate(id), Some(CellId(1)));
}

#[test]
fn fracture_depth_is_capped() {
    let mut u = Universe::new();
    let mut c = Cell::new(CellId(0), b"depth");
    floor(&mut c);
    let id = c.spawn(
        BodyKind::Prop,
        MaterialId::CONCRETE,
        50_000,
        Vec3::from_mm(300, 150, 150),
        Vec3::from_mm(0, 2_000, 0),
        Vec3::ZERO,
    );
    u.cells.insert(CellId(0), c);

    let mut generations = vec![vec![id]];
    for _ in 0..MAX_FRACTURE_DEPTH + 2 {
        // Slam the newest generation into the floor at the speed cap.
        let cell = u.cells.get_mut(&CellId(0)).unwrap();
        for id in generations.last().unwrap() {
            if let Some(b) = cell.body_mut(*id) {
                b.wake();
                b.pos.y = Fixed::from_int(2);
                b.vel = Vec3::from_mm(0, -20_000, 0);
            }
        }
        let mut next = Vec::new();
        for _ in 0..20 {
            for f in u.step(&Default::default()).fractures {
                if let FractureEvent::Body { fragments, .. } = f {
                    next.extend(fragments);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        generations.push(next);
    }
    assert_eq!(
        generations.len() as u8,
        MAX_FRACTURE_DEPTH + 1,
        "prop -> depth 1 -> depth 2, then no more"
    );
    let max_depth = u.cells[&CellId(0)]
        .bodies
        .iter()
        .map(Body::fracture_depth)
        .max()
        .unwrap();
    assert_eq!(max_depth, MAX_FRACTURE_DEPTH);
    assert_eq!(u.total_accounted_mass_g(), 50_000);
}

#[test]
fn body_cap_settles_oldest_sleeping_debris_and_conserves_mass() {
    let mut c = Cell::new(CellId(0), b"cap");
    for i in 0..MAX_DYNAMIC_BODIES_PER_CELL as i64 {
        let id = c.spawn(
            BodyKind::Debris { depth: 1 },
            MaterialId::CONCRETE,
            2_000,
            Vec3::from_mm(50, 50, 50),
            Vec3::from_mm(i * 200, 50, 0),
            Vec3::ZERO,
        );
        c.body_mut(id).unwrap().sleeping = true;
    }
    let total = c.accounted_mass_g();
    let target = c.bodies[100].id;
    c.body_mut(target).unwrap().sleeping = false;
    let Some(FractureEvent::Body { fragments, .. }) = fracture_body(&mut c, target) else {
        panic!("body did not fracture")
    };
    assert_eq!(fragments.len(), 2);
    assert!(c.bodies.len() <= MAX_DYNAMIC_BODIES_PER_CELL);
    assert_eq!(
        c.settled_g, 2_000,
        "exactly the oldest sleeping debris settled"
    );
    assert!(
        c.body(EntityId::new(CellId(0), 0)).is_none(),
        "oldest goes first"
    );
    assert_eq!(c.accounted_mass_g(), total);
}
