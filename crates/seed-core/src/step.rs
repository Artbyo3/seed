//! The universe tick: one deterministic transition of every cell.

use crate::physics::{self, Collider, ColliderSource};
use crate::world::{PanelState, Universe};

impl Universe {
    /// Advance every cell by one tick, in `CellId` order.
    pub fn step(&mut self) {
        self.tick += 1;
        let walls = &self.walls;
        for (&cid, cell) in self.cells.iter_mut() {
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
            physics::step_bodies(&mut cell.bodies, &colliders);
        }
    }
}
