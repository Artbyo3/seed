//! seed-core: the pure, headless, deterministic simulation core.
//!
//! No floats, no `HashMap`, no clocks, no threads. Same state + same inputs = same bits everywhere.

pub mod fixed;
pub mod fracture;
pub mod hash;
pub mod ids;
pub mod laws;
pub mod motor;
pub mod perception;
pub mod physics;
pub mod prng;
pub mod step;
pub mod vec;
pub mod world;

pub use fixed::Fixed;
pub use hash::Hash32;
pub use ids::{CellId, EntityId, PlayerId, WallId};
pub use laws::MaterialId;
pub use motor::MotorIntent;
pub use perception::{Emission, Perception, SeenBody, Shape};
pub use prng::Prng;
pub use step::{Impacts, PanelHit, PanelHits, StepReport, Transfer, WallStress};
pub use vec::{Aabb, Axis, Vec2, Vec3};
pub use world::{
    state_root_of, Body, BodyKind, Cell, IntRect, PanelState, StaticBox, Universe, Wall,
};
