//! Mass-conserving fracture of wall panels and free bodies.
//!
//! The fragment masses always sum exactly to the source mass. Fragments under
//! `MIN_FRAGMENT_MASS_GRAMS` become dust, and fragments that would exceed the cell's body cap
//! settle into the floor. Both are tracked as mass on the cell.

use crate::hash::canonical_bytes;
use crate::laws::{self, MaterialId};
use crate::world::{Body, BodyKind, Cell, Wall};
use crate::{CellId, EntityId, Fixed, Prng, Vec3, WallId};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FractureEvent {
    Panel {
        wall: WallId,
        panel: usize,
        cell: CellId,
        impulse: Fixed,
        fragments: Vec<EntityId>,
    },
    Body {
        body: EntityId,
        cell: CellId,
        fragments: Vec<EntityId>,
    },
}

#[derive(Serialize)]
struct PanelFractureKey {
    cell: CellId,
    wall: WallId,
    panel: u32,
    point: Vec3,
    impulse: Fixed,
}

/// Split `total` into `weights.len()` integer parts proportional to `weights`, summing exactly.
fn split_exact(total: i64, weights: &[i64]) -> Vec<i64> {
    let sum: i64 = weights.iter().sum();
    let mut parts: Vec<i64> = weights.iter().map(|w| total * w / sum).collect();
    let rest = total - parts.iter().sum::<i64>();
    *parts.last_mut().unwrap() += rest;
    parts
}

/// Make room for `wanted` new bodies by settling the oldest sleeping debris. Returns the room.
fn make_room(cell: &mut Cell, wanted: usize) -> usize {
    while cell.bodies.len() + wanted > laws::MAX_DYNAMIC_BODIES_PER_CELL {
        let Some(i) = cell
            .bodies
            .iter()
            .position(|b| b.sleeping && matches!(b.kind, BodyKind::Debris { .. }))
        else {
            break;
        };
        let b = cell.bodies.remove(i);
        cell.settled_g += b.mass_g;
    }
    laws::MAX_DYNAMIC_BODIES_PER_CELL
        .saturating_sub(cell.bodies.len())
        .min(wanted)
}

struct Fragment {
    mass_g: u64,
    half: Vec3,
    pos: Vec3,
}

fn spawn_fragments(
    cell: &mut Cell,
    frags: Vec<Fragment>,
    material: MaterialId,
    depth: u8,
    vel: Vec3,
) -> Vec<EntityId> {
    let (keep, dust): (Vec<Fragment>, Vec<Fragment>) = frags
        .into_iter()
        .partition(|f| f.mass_g >= laws::MIN_FRAGMENT_MASS_GRAMS);
    cell.dust_g += dust.iter().map(|f| f.mass_g).sum::<u64>();
    let room = make_room(cell, keep.len());
    let mut ids = Vec::new();
    for (i, f) in keep.into_iter().enumerate() {
        if i < room {
            ids.push(cell.spawn(
                BodyKind::Debris { depth },
                material,
                f.mass_g,
                f.half,
                f.pos,
                vel,
            ));
        } else {
            cell.settled_g += f.mass_g;
        }
    }
    ids
}

/// Open `panel` of `wall` and spawn its debris in `cell`. `impactor_vel` is the hitting body's
/// velocity before impact and sets the direction the debris moves.
pub fn fracture_panel(
    cell: &mut Cell,
    wall: &mut Wall,
    panel: usize,
    point: Vec3,
    impulse: Fixed,
    impactor_vel: Vec3,
) -> FractureEvent {
    wall.panels[panel] = crate::PanelState::Open;
    let rect = wall.panel_rect(panel);
    let mass = wall.panel_mass_g(panel) as i64;
    let key = PanelFractureKey {
        cell: cell.id,
        wall: wall.id,
        panel: panel as u32,
        point,
        impulse,
    };
    let mut rng = Prng::new(&canonical_bytes(&key));

    // Vertical strips along z with random proportional widths.
    let k = 2 + rng.below(3) as usize;
    let weights: Vec<i64> = (0..k).map(|_| 1 + rng.below(4) as i64).collect();
    let widths = split_exact(rect.z1 - rect.z0, &weights);
    let masses = split_exact(mass, &widths);

    // The panel's momentum gain (impulse / mass) carries the debris away from the impactor.
    let push = if mass > 0 {
        impulse / Fixed::from_ratio(mass, 1000)
    } else {
        Fixed::ZERO
    };
    let dir = if impactor_vel.x.is_negative() {
        -Fixed::ONE
    } else {
        Fixed::ONE
    };
    let vel = Vec3::new(push * dir, Fixed::ZERO, Fixed::ZERO);

    let half_t = wall.thickness_mm / 2;
    let half_y = (rect.y1 - rect.y0) / 2;
    let mut z = rect.z0;
    let frags = widths
        .iter()
        .zip(&masses)
        .map(|(&w, &m)| {
            // Fragments are 1 mm smaller than their slot on each side so they start clear of the
            // neighbouring panels and each other.
            let f = Fragment {
                mass_g: m as u64,
                half: Vec3::from_mm(half_t - 1, half_y - 1, w / 2 - 1),
                pos: Vec3::from_mm(wall.x_mm, rect.y0 + half_y, z + w / 2),
            };
            z += w;
            f
        })
        .collect();
    let fragments = spawn_fragments(cell, frags, wall.material, 1, vel);
    FractureEvent::Panel {
        wall: wall.id,
        panel,
        cell: cell.id,
        impulse,
        fragments,
    }
}

/// Split a free body in two along its longest axis.
pub fn fracture_body(cell: &mut Cell, id: EntityId) -> Option<FractureEvent> {
    let body: Body = cell.remove(id)?;
    let mut rng = Prng::new(&canonical_bytes(&(cell.id, &body)));
    let axis = crate::Axis::ALL
        .into_iter()
        .max_by_key(|&a| (body.half.get(a), core::cmp::Reverse(a)))
        .unwrap();
    let ratio = 30 + rng.below(41) as i64; // first piece takes 30..=70 %
    let masses = split_exact(body.mass_g as i64, &[ratio, 100 - ratio]);
    let full = body.half.get(axis) * Fixed::from_int(2);
    let len_a = full * Fixed::from_ratio(ratio, 100);
    let len_b = full - len_a;
    let start = body.pos.get(axis) - body.half.get(axis);
    let gap = Fixed::from_milli(1);

    let piece = |len: Fixed, offset: Fixed, mass: i64| {
        let mut half = body.half;
        half.set(axis, (len / Fixed::from_int(2) - gap).max(gap));
        let mut pos = body.pos;
        pos.set(axis, start + offset + len / Fixed::from_int(2));
        Fragment {
            mass_g: mass as u64,
            half,
            pos,
        }
    };
    let frags = vec![
        piece(len_a, Fixed::ZERO, masses[0]),
        piece(len_b, len_a, masses[1]),
    ];
    let fragments = spawn_fragments(
        cell,
        frags,
        body.material,
        body.fracture_depth() + 1,
        body.vel,
    );
    Some(FractureEvent::Body {
        body: id,
        cell: cell.id,
        fragments,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_exact_sums_to_total() {
        for (total, w) in [
            (10_000, vec![1, 2, 3]),
            (7, vec![3, 3]),
            (1_920_000, vec![4, 1, 1, 2]),
        ] {
            assert_eq!(split_exact(total, &w).iter().sum::<i64>(), total);
        }
    }
}
