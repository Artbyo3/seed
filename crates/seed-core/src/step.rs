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

/// The strongest impact one cell delivered to a wall panel during a tick's contact phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PanelHit {
    pub cell: CellId,
    pub impulse: Fixed,
    pub point: Vec3,
    pub vel_before: Vec3,
}

/// The strongest hit on each wall panel, keyed by `(wall, panel)`.
pub type PanelHits = BTreeMap<(WallId, usize), PanelHit>;

/// What the contact phase of a tick produced. Panel hits are the only part that leaves a cell:
/// the cell on the other side of a wall needs them to decide whether a shared panel breaks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Impacts {
    pub panel_hits: PanelHits,
    body_hits: BTreeMap<(CellId, EntityId), Fixed>,
}

impl Impacts {
    /// Add another cell's hits. The strongest hit on a panel wins; a tie goes to the lower cell
    /// id, which is the order a whole-universe step records them in.
    pub fn merge_panel_hits<'a>(
        &mut self,
        hits: impl IntoIterator<Item = (&'a (WallId, usize), &'a PanelHit)>,
    ) {
        for (&key, &hit) in hits {
            let wins = self.panel_hits.get(&key).is_none_or(|h| {
                hit.impulse > h.impulse || (hit.impulse == h.impulse && hit.cell < h.cell)
            });
            if wins {
                self.panel_hits.insert(key, hit);
            }
        }
    }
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
        let impacts = self.step_contacts(intents);
        self.settle(impacts)
    }

    /// First half of a tick: the clock advances, muscles push, and the bodies of every held cell
    /// move against the walls as they stood at the start of the tick.
    pub fn step_contacts(&mut self, intents: &BTreeMap<PlayerId, MotorIntent>) -> Impacts {
        self.tick += 1;
        let mut impacts = Impacts::default();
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
                record_impact(cid, &imp, &mut impacts);
            }
        }
        impacts
    }

    /// Second half of a tick: panels whose strongest hit beats their material break, struck
    /// bodies fracture, then bodies cross open portals. `impacts.panel_hits` must hold the hits
    /// from both sides of every held wall. A panel broken from a cell this universe does not hold
    /// opens here and spawns its debris over there. Bodies crossing into a cell this universe
    /// does not hold leave it, listed in the report's transfers for that cell to `receive`.
    pub fn settle(&mut self, impacts: Impacts) -> StepReport {
        let mut report = StepReport::default();
        for ((wall_id, panel), hit) in impacts.panel_hits {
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
                match self.cells.get_mut(&hit.cell) {
                    Some(cell) => report.fractures.push(fracture::fracture_panel(
                        cell,
                        wall,
                        panel,
                        hit.point,
                        hit.impulse,
                        hit.vel_before,
                    )),
                    None => wall.panels[panel] = PanelState::Open,
                }
            } else {
                report.wall_stress.push(WallStress {
                    wall: wall_id,
                    panel,
                    from_cell: hit.cell,
                    impulse: hit.impulse,
                });
            }
        }

        for ((cid, id), dv) in impacts.body_hits {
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

    /// Insert bodies that crossed into held cells from cells held elsewhere, in the tick they left.
    pub fn receive(&mut self, arrivals: &[Transfer]) {
        for t in arrivals {
            self.cells
                .get_mut(&t.to_cell)
                .expect("arrival into a held cell")
                .insert(t.entity.clone());
        }
    }

    /// Move every body whose center crossed a wall plane into the cell on the other side, when
    /// that cell is held here. Intact panels are solid and walls are thicker than one tick of travel at the speed cap,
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
                    if let Some(dest) = self.cells.get_mut(&to) {
                        dest.insert(body.clone());
                    }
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

fn record_impact(cid: CellId, imp: &Impact, impacts: &mut Impacts) {
    if let Other::Collider(ColliderSource::Panel { wall, panel }) = imp.other {
        // Strongest hit wins. Ties keep the first, which is the lowest cell and entity id.
        if impacts
            .panel_hits
            .get(&(wall, panel))
            .is_none_or(|h| imp.impulse > h.impulse)
        {
            impacts.panel_hits.insert(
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
    let e = impacts
        .body_hits
        .entry((cid, imp.body))
        .or_insert(Fixed::ZERO);
    *e = (*e).max(imp.dv);
}
