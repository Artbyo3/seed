//! Desync forensics: name the exact `(tick, cell, entity, field)` where two states differ.

use crate::block::Divergence;
use crate::{apply_tick, TickInput};
use seed_core::{Body, CellId, Hash32, Universe};
use std::collections::BTreeSet;
use std::fmt::Debug;

struct Diff<'a> {
    tick: u64,
    out: &'a mut Vec<Divergence>,
}

impl Diff<'_> {
    fn cmp<T: PartialEq + Debug>(
        &mut self,
        cell: Option<CellId>,
        entity: Option<seed_core::EntityId>,
        field: &str,
        expected: T,
        claimed: T,
    ) {
        if expected != claimed {
            self.out.push(Divergence {
                tick: self.tick,
                cell,
                entity,
                field: field.to_string(),
                expected: format!("{expected:?}"),
                claimed: format!("{claimed:?}"),
            });
        }
    }

    fn body(&mut self, cell: CellId, a: &Body, b: &Body) {
        let (c, e) = (Some(cell), Some(a.id));
        self.cmp(c, e, "kind", &a.kind, &b.kind);
        self.cmp(c, e, "material", a.material, b.material);
        self.cmp(c, e, "mass_g", a.mass_g, b.mass_g);
        self.cmp(c, e, "half", a.half, b.half);
        self.cmp(c, e, "pos.x", a.pos.x, b.pos.x);
        self.cmp(c, e, "pos.y", a.pos.y, b.pos.y);
        self.cmp(c, e, "pos.z", a.pos.z, b.pos.z);
        self.cmp(c, e, "vel.x", a.vel.x, b.vel.x);
        self.cmp(c, e, "vel.y", a.vel.y, b.vel.y);
        self.cmp(c, e, "vel.z", a.vel.z, b.vel.z);
        self.cmp(c, e, "supported", a.supported, b.supported);
        self.cmp(c, e, "sleeping", a.sleeping, b.sleeping);
        self.cmp(c, e, "rest_ticks", a.rest_ticks, b.rest_ticks);
    }
}

/// Every field that differs between two states of the same tick.
pub fn diff_states(expected: &Universe, claimed: &Universe) -> Vec<Divergence> {
    let mut out = Vec::new();
    let mut d = Diff {
        tick: expected.tick,
        out: &mut out,
    };
    d.cmp(None, None, "tick", expected.tick, claimed.tick);
    for (id, w) in &expected.walls {
        match claimed.walls.get(id) {
            Some(cw) => d.cmp(
                None,
                None,
                &format!("walls[{}].panels", id.0),
                &w.panels,
                &cw.panels,
            ),
            None => d.cmp(
                None,
                None,
                &format!("walls[{}]", id.0),
                "present",
                "missing",
            ),
        }
    }
    let cells: BTreeSet<CellId> = expected
        .cells
        .keys()
        .chain(claimed.cells.keys())
        .copied()
        .collect();
    for cid in cells {
        let (Some(a), Some(b)) = (expected.cells.get(&cid), claimed.cells.get(&cid)) else {
            d.cmp(
                Some(cid),
                None,
                "cell",
                expected.cells.contains_key(&cid),
                claimed.cells.contains_key(&cid),
            );
            continue;
        };
        let c = Some(cid);
        d.cmp(c, None, "next_local", a.next_local, b.next_local);
        d.cmp(c, None, "rng", &a.rng, &b.rng);
        d.cmp(c, None, "dust_g", a.dust_g, b.dust_g);
        d.cmp(c, None, "settled_g", a.settled_g, b.settled_g);
        d.cmp(c, None, "statics", &a.statics, &b.statics);
        let ids: BTreeSet<_> = a.bodies.iter().chain(&b.bodies).map(|x| x.id).collect();
        for id in ids {
            match (a.body(id), b.body(id)) {
                (Some(x), Some(y)) => d.body(cid, x, y),
                (x, y) => d.cmp(c, Some(id), "present", x.is_some(), y.is_some()),
            }
        }
    }
    out
}

/// Replay `inputs` from `start`, comparing each tick's root with `observed` (e.g. the roots in a
/// peer's blocks). Returns the first tick that disagrees and our state at that tick.
pub fn first_divergence(
    mut start: Universe,
    inputs: &[TickInput],
    observed: &[Hash32],
) -> Option<(u64, Universe)> {
    for (input, root) in inputs.iter().zip(observed) {
        apply_tick(&mut start, input);
        if start.state_root() != *root {
            return Some((start.tick, start));
        }
    }
    None
}
