//! Laws 2 and 3: what a Nerve Terminal is allowed to perceive.
//!
//! A terminal sees its own cell, the walls bounding it, boundary emissions on those walls, and
//! other-cell bodies only where a sightline from its eye passes through an open portal. While
//! every panel is intact, nothing from the other cell is ever put into a `Perception`.

use crate::laws;
use crate::step::StepReport;
use crate::world::{Body, BodyKind, StaticBox, Universe, Wall};
use crate::{CellId, EntityId, Fixed, MaterialId, PlayerId, Vec3, WallId};
use serde::{Deserialize, Serialize};

/// Cosmetic body category. Carries no identity: other players are just `Avatar`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Shape {
    Prop,
    Debris,
    Avatar,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SeenBody {
    pub id: EntityId,
    pub cell: CellId,
    pub shape: Shape,
    pub material: MaterialId,
    pub half: Vec3,
    pub pos: Vec3,
    pub vel: Vec3,
}

/// A physical signal that crossed a solid boundary. No entity data.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Emission {
    /// Impact felt through an intact wall panel from the other side.
    StructuralStress {
        wall: WallId,
        panel: u32,
        impulse: Fixed,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Perception {
    pub tick: u64,
    pub cell: CellId,
    /// The viewer's own avatar.
    pub me: Option<EntityId>,
    pub eye: Vec3,
    pub bodies: Vec<SeenBody>,
    /// Shell geometry of the viewer's cell, plus of neighbours seen through open portals.
    pub statics: Vec<StaticBox>,
    pub walls: Vec<Wall>,
    pub emissions: Vec<Emission>,
}

/// Eye height below the top of the avatar's box (m).
const EYE_DROP_MM: i64 = 150;

fn seen(b: &Body, cell: CellId) -> SeenBody {
    let shape = match b.kind {
        BodyKind::Prop => Shape::Prop,
        BodyKind::Debris { .. } => Shape::Debris,
        BodyKind::Avatar(_) => Shape::Avatar,
    };
    SeenBody {
        id: b.id,
        cell,
        shape,
        material: b.material,
        half: b.half,
        pos: b.pos,
        vel: b.vel,
    }
}

/// Does the segment `eye -> p` pass through an open panel of `wall`, entering and leaving the
/// wall slab inside the same panel rectangle?
fn sightline_through_portal(wall: &Wall, eye: Vec3, p: Vec3) -> bool {
    let half_t = Fixed::from_milli(wall.thickness_mm / 2);
    let plane = wall.plane_x();
    let (near, far) = if eye.x < plane {
        (plane - half_t, plane + half_t)
    } else {
        (plane + half_t, plane - half_t)
    };
    let crosses = |x: Fixed| (eye.x - x).is_negative() != (p.x - x).is_negative();
    if !crosses(near) || !crosses(far) {
        return false;
    }
    let at = |x: Fixed| {
        let t = (x - eye.x) / (p.x - eye.x);
        (eye.y + (p.y - eye.y) * t, eye.z + (p.z - eye.z) * t)
    };
    let (a, b) = (at(near), at(far));
    wall.open_rects().any(|(_, r)| {
        let inside = |(y, z): (Fixed, Fixed)| {
            y >= Fixed::from_milli(r.y0)
                && y <= Fixed::from_milli(r.y1)
                && z >= Fixed::from_milli(r.z0)
                && z <= Fixed::from_milli(r.z1)
        };
        inside(a) && inside(b)
    })
}

/// Center and corners of the body now and two ticks ahead (causal lookahead margin).
fn sample_points(b: &Body) -> Vec<Vec3> {
    let ahead = b.vel.scale(laws::DT * Fixed::from_int(2));
    let mut pts = Vec::with_capacity(18);
    for base in [b.pos, b.pos + ahead] {
        pts.push(base);
        for sx in [-1, 1] {
            for sy in [-1, 1] {
                for sz in [-1, 1] {
                    let s = |v: Fixed, k: i32| v * Fixed::from_int(k);
                    pts.push(base + Vec3::new(s(b.half.x, sx), s(b.half.y, sy), s(b.half.z, sz)));
                }
            }
        }
    }
    pts
}

impl Universe {
    pub fn avatar_of(&self, player: PlayerId) -> Option<(CellId, &Body)> {
        self.cells.values().find_map(|c| {
            c.bodies
                .iter()
                .find(|b| b.kind == BodyKind::Avatar(player))
                .map(|b| (c.id, b))
        })
    }

    /// Build the perception for `player`. `report` supplies this tick's boundary emissions.
    pub fn perceive(&self, player: PlayerId, report: Option<&StepReport>) -> Option<Perception> {
        let (cell_id, me) = self.avatar_of(player)?;
        let eye = me.pos
            + Vec3::new(
                Fixed::ZERO,
                me.half.y - Fixed::from_milli(EYE_DROP_MM),
                Fixed::ZERO,
            );
        let cell = &self.cells[&cell_id];
        let mut bodies: Vec<SeenBody> = cell.bodies.iter().map(|b| seen(b, cell_id)).collect();
        let mut statics = cell.statics.clone();
        let walls: Vec<Wall> = self
            .walls
            .values()
            .filter(|w| w.touches(cell_id))
            .cloned()
            .collect();

        for wall in &walls {
            if wall.open_rects().next().is_none() {
                continue; // Closed portal: zero bytes from the other side.
            }
            let other = &self.cells[&wall.other_side(cell_id)];
            statics.extend(other.statics.iter().cloned());
            bodies.extend(
                other
                    .bodies
                    .iter()
                    .filter(|b| {
                        sample_points(b)
                            .into_iter()
                            .any(|p| sightline_through_portal(wall, eye, p))
                    })
                    .map(|b| seen(b, other.id)),
            );
        }

        let emissions = report
            .map(|r| {
                r.wall_stress
                    .iter()
                    .filter(|s| s.from_cell != cell_id && walls.iter().any(|w| w.id == s.wall))
                    .map(|s| Emission::StructuralStress {
                        wall: s.wall,
                        panel: s.panel as u32,
                        impulse: s.impulse,
                    })
                    .collect()
            })
            .unwrap_or_default();

        Some(Perception {
            tick: self.tick,
            cell: cell_id,
            me: Some(me.id),
            eye,
            bodies,
            statics,
            walls,
            emissions,
        })
    }
}
