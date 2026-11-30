//! The Leaf demo world: every wall shows a different law at work.

use seed_core::{BodyKind, CellId, MaterialId, PanelState, Shape, Universe, Vec3, WallId};
use seed_determinism::*;

fn open(u: &Universe, wall: u32) -> usize {
    u.walls[&WallId(wall)]
        .panels
        .iter()
        .filter(|p| **p == PanelState::Open)
        .count()
}

#[test]
fn leaf_grows_five_rooms_and_four_kinds_of_wall() {
    let g = leaf();
    let u = &g.universe;
    assert_eq!(u.cells.len(), 5);
    let kinds: Vec<(MaterialId, usize)> = (0..4)
        .map(|w| (u.walls[&WallId(w)].material, open(u, w)))
        .collect();
    assert_eq!(
        kinds,
        vec![
            (MaterialId::CONCRETE, 4),
            (MaterialId::WOOD, 0),
            (MaterialId::CONCRETE, 0),
            (MaterialId::STONE, 1)
        ],
        "doorway, wooden wall, concrete wall, stone wall with a window"
    );
    assert_eq!(g, leaf(), "growing is a pure function");
    // Nothing starts inside anything else: two seconds of physics leave every prop in place.
    let settled = run(u.clone(), 120);
    for (a, b) in u
        .cells
        .values()
        .flat_map(|c| &c.bodies)
        .zip(settled.cells.values().flat_map(|c| &c.bodies))
    {
        let moved = (a.pos - b.pos).length();
        assert!(
            moved < seed_core::Fixed::from_milli(20),
            "{} jumped {moved} m at start",
            a.id
        );
    }
    assert_eq!(
        Some(u.state_root().to_hex()),
        golden("leaf_grown"),
        "{}",
        report(u)
    );
}

#[test]
fn the_tour_walks_through_the_doorway_then_sprints_through_wood() {
    let mut a_cells = Vec::new();
    let mut wood_open_at_400 = None;
    let mut b_saw_a_before_break = false;
    let mut b_saw_a_after_break = false;
    let u = leaf_tour(900, |u| {
        let (cell, _) = u.avatar_of(LEAF_A).unwrap();
        if a_cells.last() != Some(&cell) {
            a_cells.push(cell);
        }
        if u.tick == 400 {
            wood_open_at_400 = Some(open(u, 1));
        }
        let b = u.perceive(LEAF_B, None).unwrap();
        let sees_a = b
            .bodies
            .iter()
            .any(|x| x.shape == Shape::Avatar && Some(x.id) != b.me);
        if open(u, 1) == 0 {
            b_saw_a_before_break |= sees_a;
            assert!(
                b.bodies.iter().all(|x| x.cell != CellId(1)),
                "tick {}: B saw into the base through wood",
                u.tick
            );
        } else {
            b_saw_a_after_break |= sees_a;
        }
    });
    assert_eq!(
        a_cells,
        vec![CellId(0), CellId(1)],
        "A is handed from the stem to the base through the doorway"
    );
    assert_eq!(
        wood_open_at_400,
        Some(0),
        "walking pace does not break the wooden wall"
    );
    assert!(open(&u, 1) >= 1, "a sprint does");
    assert!(
        !b_saw_a_before_break && b_saw_a_after_break,
        "B sees A only once the wood breaks"
    );
    let wood = u
        .cells
        .values()
        .flat_map(|c| &c.bodies)
        .filter(|b| b.material == MaterialId::WOOD && matches!(b.kind, BodyKind::Debris { .. }))
        .count();
    assert!(wood > 0, "the wall left wooden debris");
    assert_eq!(
        Some(u.state_root().to_hex()),
        golden("leaf_tour"),
        "{}",
        report(&u)
    );
}

#[test]
fn the_stone_window_shows_part_of_the_sealed_tip() {
    let g = leaf();
    let mut u = g.universe;
    let window = u.walls[&WallId(3)].clone();
    let viewer = seed_core::PlayerId([0xC; 32]);
    // Stand in the upper room four meters from the stone wall, just beside the window's axis.
    let x = window.x_mm - 4_000;
    u.spawn_avatar(viewer, CellId(3), Vec3::from_mm(x, 902, 600))
        .unwrap();
    let p = u.perceive(viewer, None).unwrap();
    let in_tip = u.cells[&CellId(4)].bodies.len();
    let seen = p.bodies.iter().filter(|b| b.cell == CellId(4)).count();
    assert!(
        seen >= 1 && seen < in_tip,
        "saw {seen} of {in_tip} tip bodies through the window"
    );
    assert_eq!(open(&u, 3), 1);
    assert!(
        MaterialId::STONE.props().panel_break_impulse.unwrap() > seed_core::Fixed::from_int(480),
        "a sprint cannot break stone"
    );
}
