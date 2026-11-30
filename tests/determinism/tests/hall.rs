//! `gen/hall/0`: twelve rooms in a row that start at rest, joined by doorways and breakable walls.

use seed_core::{CellId, MaterialId, PanelState};
use std::collections::BTreeMap;

const HALL_JSON: &str = include_str!("../../../seeds/hall_v0.json");

#[test]
fn hall_grows_twelve_rooms_that_start_at_rest() {
    let seed = seed_format::Seed::from_json(HALL_JSON).unwrap();
    let grown = seed_gen::grow(&seed).unwrap();
    assert_eq!(grown, seed_gen::grow(&seed).unwrap(), "growth is pure");
    let mut u = grown.universe;
    assert_eq!(u.cells.len(), seed_format::HALL_ROOMS);
    assert_eq!(u.walls.len(), seed_format::HALL_ROOMS - 1);
    for (i, w) in u.walls.values().enumerate() {
        let open = w.panels.iter().filter(|p| **p == PanelState::Open).count();
        match i % 3 {
            0 => assert_eq!(
                (w.material, open),
                (MaterialId::CONCRETE, 4),
                "wall {i}: doorway"
            ),
            1 => assert_eq!((w.material, open), (MaterialId::WOOD, 0), "wall {i}: wood"),
            _ => assert_eq!(
                (w.material, open),
                (MaterialId::CONCRETE, 0),
                "wall {i}: concrete"
            ),
        }
    }
    for (id, (cell, _)) in &grown.anchors {
        assert!(u.cells.contains_key(cell), "anchor {id} is in a real cell");
    }

    let before: BTreeMap<_, _> = u
        .cells
        .values()
        .flat_map(|c| c.bodies.iter().map(move |b| (b.id, (c.id, b.pos))))
        .collect();
    assert!(
        before.len() >= 3 * seed_format::HALL_ROOMS,
        "every room is furnished"
    );
    for _ in 0..300 {
        let report = u.step(&BTreeMap::new());
        assert!(report.fractures.is_empty() && report.transfers.is_empty());
    }
    for c in u.cells.values() {
        for b in &c.bodies {
            let (cell, pos) = before[&b.id];
            assert_eq!(cell, c.id);
            assert!(
                (b.pos - pos).length() < seed_core::Fixed::from_milli(50),
                "{:?} in {:?} settled more than 5 cm",
                b.id,
                CellId(c.id.0)
            );
        }
    }
}
