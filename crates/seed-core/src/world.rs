//! Canonical universe state: causal cells, the walls between them, and the bodies inside.

use crate::hash::{hash_canonical, merkle_root, Hash32};
use crate::laws::MaterialId;
use crate::{Aabb, CellId, EntityId, Fixed, PlayerId, Prng, Vec3, WallId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BodyKind {
    Prop,
    /// Fragment of a fractured panel or body. `depth` counts fractures that produced it.
    Debris {
        depth: u8,
    },
    Avatar(PlayerId),
}

/// A dynamic rigid body. laws/0 bodies are axis-aligned boxes (no rotation).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Body {
    pub id: EntityId,
    pub kind: BodyKind,
    pub material: MaterialId,
    pub mass_g: u64,
    pub half: Vec3,
    pub pos: Vec3,
    pub vel: Vec3,
    /// Something solid is directly under the body (set during the last step).
    pub supported: bool,
    pub sleeping: bool,
    pub rest_ticks: u16,
}

impl Body {
    pub fn aabb(&self) -> Aabb {
        Aabb::from_center_half(self.pos, self.half)
    }

    pub fn mass_kg(&self) -> Fixed {
        Fixed::from_ratio(self.mass_g as i64, 1000)
    }

    pub fn fracture_depth(&self) -> u8 {
        match self.kind {
            BodyKind::Prop => 0,
            BodyKind::Debris { depth } => depth,
            BodyKind::Avatar(_) => u8::MAX,
        }
    }

    pub fn is_avatar(&self) -> bool {
        matches!(self.kind, BodyKind::Avatar(_))
    }

    pub fn wake(&mut self) {
        if self.sleeping {
            self.sleeping = false;
            self.rest_ticks = 0;
        }
    }
}

/// Immovable matter: floors, ceilings, outer walls.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StaticBox {
    pub aabb: Aabb,
    pub material: MaterialId,
}

/// Integer rectangle (mm) in a wall's y-z plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct IntRect {
    pub z0: i64,
    pub y0: i64,
    pub z1: i64,
    pub y1: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PanelState {
    Opaque,
    /// Fractured. The panel's rectangle is now an open portal.
    Open,
}

/// A destructible wall on the plane `x = x_mm` separating `neg_cell` (x < plane) from
/// `pos_cell` (x > plane). Panels form a `rows x cols` grid, row-major from the bottom-left (min y, min z).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Wall {
    pub id: WallId,
    pub neg_cell: CellId,
    pub pos_cell: CellId,
    pub x_mm: i64,
    pub thickness_mm: i64,
    pub y0_mm: i64,
    pub y1_mm: i64,
    pub z0_mm: i64,
    pub z1_mm: i64,
    pub rows: u16,
    pub cols: u16,
    pub material: MaterialId,
    pub panels: Vec<PanelState>,
}

impl Wall {
    pub fn touches(&self, cell: CellId) -> bool {
        self.neg_cell == cell || self.pos_cell == cell
    }

    pub fn other_side(&self, cell: CellId) -> CellId {
        if cell == self.neg_cell {
            self.pos_cell
        } else {
            self.neg_cell
        }
    }

    pub fn panel_rect(&self, i: usize) -> IntRect {
        let (row, col) = (
            (i / self.cols as usize) as i64,
            (i % self.cols as usize) as i64,
        );
        let (rows, cols) = (self.rows as i64, self.cols as i64);
        let ys = |r: i64| self.y0_mm + (self.y1_mm - self.y0_mm) * r / rows;
        let zs = |c: i64| self.z0_mm + (self.z1_mm - self.z0_mm) * c / cols;
        IntRect {
            z0: zs(col),
            y0: ys(row),
            z1: zs(col + 1),
            y1: ys(row + 1),
        }
    }

    pub fn panel_aabb(&self, i: usize) -> Aabb {
        let r = self.panel_rect(i);
        let t = self.thickness_mm / 2;
        Aabb {
            min: Vec3::from_mm(self.x_mm - t, r.y0, r.z0),
            max: Vec3::from_mm(self.x_mm + t, r.y1, r.z1),
        }
    }

    pub fn panel_mass_g(&self, i: usize) -> u64 {
        let r = self.panel_rect(i);
        let volume_mm3 = ((r.z1 - r.z0) * (r.y1 - r.y0) * self.thickness_mm) as u128;
        // kg/m³ * mm³ / 1e9 = kg  ->  * 1e3 = g
        (volume_mm3 * self.material.props().density_kg_m3 as u128 / 1_000_000) as u64
    }

    pub fn plane_x(&self) -> Fixed {
        Fixed::from_milli(self.x_mm)
    }

    pub fn open_rects(&self) -> impl Iterator<Item = (usize, IntRect)> + '_ {
        (0..self.panels.len())
            .filter(|&i| self.panels[i] == PanelState::Open)
            .map(|i| (i, self.panel_rect(i)))
    }
}

/// A causal cell: one deterministic volume with its own entity table and PRNG.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Cell {
    pub id: CellId,
    pub statics: Vec<StaticBox>,
    /// Sorted by `EntityId`.
    pub bodies: Vec<Body>,
    pub next_local: u32,
    pub rng: Prng,
    /// Mass (g) that dissolved into cosmetic dust (fragments under the minimum mass).
    pub dust_g: u64,
    /// Mass (g) of debris settled into the floor to respect the body cap.
    pub settled_g: u64,
}

impl Cell {
    pub fn new(id: CellId, rng_material: &[u8]) -> Self {
        Cell {
            id,
            statics: Vec::new(),
            bodies: Vec::new(),
            next_local: 0,
            rng: Prng::new(rng_material),
            dust_g: 0,
            settled_g: 0,
        }
    }

    pub fn alloc_id(&mut self) -> EntityId {
        let id = EntityId::new(self.id, self.next_local);
        self.next_local += 1;
        id
    }

    pub fn spawn(
        &mut self,
        kind: BodyKind,
        material: MaterialId,
        mass_g: u64,
        half: Vec3,
        pos: Vec3,
        vel: Vec3,
    ) -> EntityId {
        let id = self.alloc_id();
        self.insert(Body {
            id,
            kind,
            material,
            mass_g,
            half,
            pos,
            vel,
            supported: false,
            sleeping: false,
            rest_ticks: 0,
        });
        id
    }

    /// Insert keeping `bodies` sorted by id.
    pub fn insert(&mut self, body: Body) {
        let at = self.bodies.partition_point(|b| b.id < body.id);
        self.bodies.insert(at, body);
    }

    pub fn body(&self, id: EntityId) -> Option<&Body> {
        self.bodies
            .binary_search_by_key(&id, |b| b.id)
            .ok()
            .map(|i| &self.bodies[i])
    }

    pub fn body_mut(&mut self, id: EntityId) -> Option<&mut Body> {
        self.bodies
            .binary_search_by_key(&id, |b| b.id)
            .ok()
            .map(move |i| &mut self.bodies[i])
    }

    pub fn remove(&mut self, id: EntityId) -> Option<Body> {
        self.bodies
            .binary_search_by_key(&id, |b| b.id)
            .ok()
            .map(|i| self.bodies.remove(i))
    }

    /// Mass held by bodies plus mass that left the physics as dust or settled debris.
    pub fn accounted_mass_g(&self) -> u64 {
        self.bodies.iter().map(|b| b.mass_g).sum::<u64>() + self.dust_g + self.settled_g
    }

    pub fn entity_hashes(&self) -> Vec<(EntityId, Hash32)> {
        self.bodies
            .iter()
            .map(|b| (b.id, hash_canonical("the-seed entity v0", b)))
            .collect()
    }
}

#[derive(Serialize)]
struct CellMeta<'a> {
    tick: u64,
    id: CellId,
    statics: &'a [StaticBox],
    next_local: u32,
    rng: &'a Prng,
    dust_g: u64,
    settled_g: u64,
}

/// The whole canonical state a Fabric node simulates.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Universe {
    pub tick: u64,
    pub cells: BTreeMap<CellId, Cell>,
    pub walls: BTreeMap<WallId, Wall>,
}

impl Universe {
    pub fn new() -> Self {
        Universe {
            tick: 0,
            cells: BTreeMap::new(),
            walls: BTreeMap::new(),
        }
    }

    /// Merkle root over the cell's metadata, its adjacent walls, then each entity hash in id order.
    pub fn cell_root(&self, id: CellId) -> Hash32 {
        let Some(cell) = self.cells.get(&id) else {
            return Hash32::default();
        };
        let meta = CellMeta {
            tick: self.tick,
            id,
            statics: &cell.statics,
            next_local: cell.next_local,
            rng: &cell.rng,
            dust_g: cell.dust_g,
            settled_g: cell.settled_g,
        };
        let mut leaves = vec![hash_canonical("the-seed cell meta v0", &meta)];
        leaves.extend(
            self.walls
                .values()
                .filter(|w| w.touches(id))
                .map(|w| hash_canonical("the-seed wall v0", w)),
        );
        leaves.extend(cell.entity_hashes().into_iter().map(|(_, h)| h));
        merkle_root(&leaves)
    }

    pub fn cell_roots(&self) -> BTreeMap<CellId, Hash32> {
        self.cells
            .keys()
            .map(|&id| (id, self.cell_root(id)))
            .collect()
    }

    pub fn state_root(&self) -> Hash32 {
        state_root_of(self.tick, self.cell_roots().into_values())
    }

    /// One cell and the walls that bound it: what a Fabric node holds to sequence or witness
    /// that cell. The shard's `cell_root(id)` equals this universe's.
    pub fn shard(&self, id: CellId) -> Universe {
        Universe {
            tick: self.tick,
            cells: self
                .cells
                .get(&id)
                .map(|c| (id, c.clone()))
                .into_iter()
                .collect(),
            walls: self
                .walls
                .iter()
                .filter(|(_, w)| w.touches(id))
                .map(|(&wid, w)| (wid, w.clone()))
                .collect(),
        }
    }

    /// Find which cell currently owns an entity.
    pub fn locate(&self, id: EntityId) -> Option<CellId> {
        self.cells
            .values()
            .find(|c| c.body(id).is_some())
            .map(|c| c.id)
    }

    pub fn body(&self, id: EntityId) -> Option<&Body> {
        self.cells.values().find_map(|c| c.body(id))
    }

    pub fn total_accounted_mass_g(&self) -> u64 {
        self.cells.values().map(Cell::accounted_mass_g).sum()
    }
}

/// The universe root at `tick` over every cell's root in `CellId` order, so cells held on
/// different machines still report one world root.
pub fn state_root_of(tick: u64, cell_roots: impl IntoIterator<Item = Hash32>) -> Hash32 {
    let mut leaves = vec![hash_canonical("the-seed tick v0", &tick)];
    leaves.extend(cell_roots);
    merkle_root(&leaves)
}

impl Default for Universe {
    fn default() -> Self {
        Self::new()
    }
}
