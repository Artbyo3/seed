//! The universe tick: one deterministic transition of every cell.
//!
//! Order within a tick: physics per cell (in `CellId` order), then panel fractures, then body
//! fractures, then portal transfers. Every collection is walked in id order.

use crate::fracture::{self, FractureEvent};
use crate::laws;
use crate::motor::{self, MotorIntent};
use crate::physics::{self, Collider, ColliderSource, Impact, Other};
use crate::world::BodyKind;
use crate::world::{Body, PanelState, Universe};
use crate::{CellId, EntityId, Fixed, MaterialId, PlayerId, Vec3, WallId};
use std::collections::BTreeMap;

/// A body that crossed a portal: removed from `from`, inserted into `to` in the same tick.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Transfer {
    pub entity: Body,
    pub from_cell: CellId,
    pub to_cell: CellId,
    pub arrival_tick: u64,
}

/// Impulse delivered to an intact wall panel. Felt on both sides of the wall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WallStress {
    pub wall: WallId,
    pub panel: usize,
    pub from_cell: CellId,
    pub impulse: Fixed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StepReport {
    pub fractures: Vec<FractureEvent>,
    pub transfers: Vec<Transfer>,
    pub wall_stress: Vec<WallStress>,
}

struct PanelHit {
    cell: CellId,
    impulse: Fixed,
    point: Vec3,
    vel_before: Vec3,
}

impl Universe {
    /// Place a new avatar body for `player`. Spawning belongs to the world's host (generator,
    /// Fabric handshake), never to a player's motor input.
    pub fn spawn_avatar(&mut self, player: PlayerId, cell: CellId, pos: Vec3) -> Option<EntityId> {
        let [hx, hy, hz] = laws::AVATAR_HALF_MM;
        let half = Vec3::from_mm(hx, hy, hz);
        let pos = Vec3::new(pos.x, pos.y.max(half.y + Fixed::from_milli(2)), pos.z);
        let c = self.cells.get_mut(&cell)?;
        Some(c.spawn(
            BodyKind::Avatar(player),
            MaterialId::FLESH,
            laws::AVATAR_MASS_GRAMS,
            half,
            pos,
            Vec3::ZERO,
        ))
    }

    /// Advance every cell by one tick. `intents` holds at most one motor intent per player
    /// (`MAX_MOTOR_FRAMES_PER_PLAYER_PER_TICK`); players without an avatar are ignored.
    pub fn step(&mut self, intents: &BTreeMap<PlayerId, MotorIntent>) -> StepReport {
        self.tick += 1;
        let mut report = StepReport::default();
        let mut panel_hits: BTreeMap<(WallId, usize), PanelHit> = BTreeMap::new();
        let mut body_hits: BTreeMap<(CellId, EntityId), Fixed> = BTreeMap::new();

        let walls = &self.walls;
        for (&cid, cell) in self.cells.iter_mut() {
            for i in 0..cell.bodies.len() {
                if let BodyKind::Avatar(p) = cell.bodies[i].kind {
                    if let Some(intent) = intents.get(&p) {
                        motor::apply_intent(cell, i, intent);
                    }
                }
            }
            let mut colliders: Vec<Collider> = cell.statics.iter().map(Collider::from).collect();
            for w in walls.values().filter(|w| w.touches(cid)) {
                for (i, p) in w.panels.iter().enumerate() {
                    if *p == PanelState::Opaque {
                        colliders.push(Collider {
                            aabb: w.panel_aabb(i),
                            material: w.material,
                            source: ColliderSource::Panel {
                                wall: w.id,
                                panel: i,
                            },
                        });
                    }
                }
            }
            for imp in physics::step_bodies(&mut cell.bodies, &colliders) {
                record_impact(cid, &imp, &mut panel_hits, &mut body_hits);
            }
        }

        for ((wall_id, panel), hit) in panel_hits {
            let wall = self
                .walls
                .get_mut(&wall_id)
                .expect("impact on a known wall");
            let breaks = wall
                .material
                .props()
                .panel_break_impulse
                .is_some_and(|t| hit.impulse > t);
            if breaks && wall.panels[panel] == PanelState::Opaque {
                let cell = self
                    .cells
                    .get_mut(&hit.cell)
                    .expect("impact in a known cell");
                report.fractures.push(fracture::fracture_panel(
                    cell,
                    wall,
                    panel,
                    hit.point,
                    hit.impulse,
                    hit.vel_before,
                ));
            } else {
                report.wall_stress.push(WallStress {
                    wall: wall_id,
                    panel,
                    from_cell: hit.cell,
                    impulse: hit.impulse,
                });
            }
        }

        for ((cid, id), dv) in body_hits {
            let cell = self.cells.get_mut(&cid).expect("known cell");
            let Some(body) = cell.body(id) else { continue };
            let breaks = body
                .material
                .props()
                .body_break_speed
                .is_some_and(|t| dv > t);
            if breaks && body.fracture_depth() < laws::MAX_FRACTURE_DEPTH {
                report.fractures.extend(fracture::fracture_body(cell, id));
            }
        }

        report.transfers = self.cross_portals();
        report
    }

    /// Move every body whose center crossed a wall plane into the cell on the other side.
    /// Intact panels are solid and walls are thicker than one tick of travel at the speed cap,
    /// so only bodies passing through open panels can cross.
    fn cross_portals(&mut self) -> Vec<Transfer> {
        let mut transfers = Vec::new();
        for wall in self.walls.values() {
            let plane = wall.plane_x();
            for (from, to, crossed) in [
                (wall.neg_cell, wall.pos_cell, true),
                (wall.pos_cell, wall.neg_cell, false),
            ] {
                let Some(cell) = self.cells.get(&from) else {
                    continue;
                };
                let movers: Vec<EntityId> = cell
                    .bodies
                    .iter()
                    .filter(|b| (b.pos.x > plane) == crossed && b.pos.x != plane)
                    .map(|b| b.id)
                    .collect();
                for id in movers {
                    let body = self.cells.get_mut(&from).unwrap().remove(id).unwrap();
                    self.cells
                        .get_mut(&to)
                        .expect("wall joins known cells")
                        .insert(body.clone());
                    transfers.push(Transfer {
                        entity: body,
                        from_cell: from,
                        to_cell: to,
                        arrival_tick: self.tick,
                    });
                }
            }
        }
        transfers
    }
}

fn record_impact(
    cid: CellId,
    imp: &Impact,
    panels: &mut BTreeMap<(WallId, usize), PanelHit>,
    bodies: &mut BTreeMap<(CellId, EntityId), Fixed>,
) {
    if let Other::Collider(ColliderSource::Panel { wall, panel }) = imp.other {
        // Strongest hit wins. Ties keep the first, which is the lowest cell and entity id.
        if panels
            .get(&(wall, panel))
            .is_none_or(|h| imp.impulse > h.impulse)
        {
            panels.insert(
                (wall, panel),
                PanelHit {
                    cell: cid,
                    impulse: imp.impulse,
                    point: imp.point,
                    vel_before: imp.vel_before,
                },
            );
        }
    }
    let e = bodies.entry((cid, imp.body)).or_insert(Fixed::ZERO);
    *e = (*e).max(imp.dv);
}
