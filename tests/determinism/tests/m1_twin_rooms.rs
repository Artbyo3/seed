use seed_core::{CellId, PanelState, WallId};
use seed_determinism::*;

#[test]
fn twin_rooms_graph_matches_golden_root() {
    let a = twin_rooms();
    assert_eq!(a, twin_rooms(), "growing is a pure function");
    assert_eq!(a.cells.len(), 2);
    assert_eq!(a.walls[&WallId(0)].panels.len(), 16);
    assert!(
        a.cells.values().all(|c| c.bodies.len() == 5),
        "2 beams + 3 crates per room"
    );
    assert_eq!(
        Some(a.state_root().to_hex()),
        golden("m1_twin_rooms_grown"),
        "{}",
        report(&a)
    );
}

#[test]
fn smash_opens_a_portal_conserves_mass_and_matches_golden() {
    let start = twin_rooms_smash();
    let mass = start.total_accounted_mass_g();
    let panel_g = start.walls[&WallId(0)].panel_mass_g(0);
    let u = run(start, 1_200);
    let open = u.walls[&WallId(0)]
        .panels
        .iter()
        .filter(|p| **p == PanelState::Open)
        .count();
    assert!(open >= 1, "the block must break at least one panel");
    assert_eq!(u.total_accounted_mass_g(), mass + open as u64 * panel_g);
    let debris_in_b = u.cells[&CellId(1)]
        .bodies
        .iter()
        .filter(|b| matches!(b.kind, seed_core::BodyKind::Debris { .. }))
        .count();
    assert!(
        debris_in_b > 0,
        "debris must fly through the hole into room B"
    );
    println!("open panels {open}, debris in room B {debris_in_b}");
    println!("{}", report(&u));
    assert_eq!(Some(u.state_root().to_hex()), golden("m1_twin_rooms_smash"));
}
