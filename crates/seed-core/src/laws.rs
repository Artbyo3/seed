//! `laws/0`: the immutable constants and material table of the first law version.
//!
//! Changing any value here changes every state root. Breaking changes bump to `laws/1`.

use crate::Fixed;
use serde::{Deserialize, Serialize};

pub const LAWS_ID: &str = "laws/0";

pub const TICK_HZ: i64 = 60;
pub const DT: Fixed = Fixed::from_ratio(1, TICK_HZ);
pub const GRAVITY: Fixed = Fixed::from_milli(9_810);
pub const SOLVER_ITERATIONS: usize = 4;

/// Per-axis speed cap. 20 m/s moves 0.33 m per tick, less than any wall is thick, so nothing
/// tunnels through matter.
pub const MAX_SPEED: Fixed = Fixed::from_int(20);
/// Thinnest legal static wall. Thicker than one tick of travel at `MAX_SPEED`, so no body can
/// skip over a wall between ticks.
pub const MIN_WALL_THICKNESS_MM: i64 = 350;
/// Bodies that move less than this per tick (squared, m²; 0.5 mm) for `SLEEP_TICKS` while
/// supported go to sleep. Displacement, not velocity: resting contact leaves residual velocity.
pub const SLEEP_DISPLACEMENT_SQ: Fixed = Fixed::from_ratio(1, 4_000_000);
pub const SLEEP_TICKS: u16 = 30;
/// An approach faster than this (m/s) wakes a sleeping body.
pub const WAKE_SPEED: Fixed = Fixed::from_ratio(1, 10);

// Physics gas limits (spec 7.3).
pub const MAX_FRACTURE_DEPTH: u8 = 2;
pub const MIN_FRAGMENT_MASS_GRAMS: u64 = 500;
pub const MAX_DYNAMIC_BODIES_PER_CELL: usize = 256;
pub const MAX_MOTOR_FRAMES_PER_PLAYER_PER_TICK: usize = 1;
pub const MAX_BLOCK_BYTES: usize = 65_536;

// Muscle limits for an avatar body.
pub const AVATAR_MASS_GRAMS: u64 = 80_000;
pub const AVATAR_HALF_MM: [i64; 3] = [300, 900, 300];
/// Peak horizontal walking/sprinting force (N).
pub const MAX_WALK_FORCE: Fixed = Fixed::from_int(1_600);
/// Top speed the legs can drive toward (m/s).
pub const MAX_WALK_SPEED: Fixed = Fixed::from_int(6);
/// One jump's vertical impulse at full effort (N·s). Only applies with ground under the feet.
pub const MAX_JUMP_IMPULSE: Fixed = Fixed::from_int(320);
/// Arm reach measured from the avatar's center (m).
pub const ARM_REACH: Fixed = Fixed::from_milli(900);
/// Peak hand push force (N).
pub const MAX_HAND_FORCE: Fixed = Fixed::from_int(600);

#[cfg(test)]
mod tests {
    #[test]
    fn speed_cap_cannot_tunnel_through_the_thinnest_wall() {
        let per_tick_mm = (super::MAX_SPEED * super::DT).to_milli();
        assert!(
            per_tick_mm < super::MIN_WALL_THICKNESS_MM,
            "{per_tick_mm} mm/tick"
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct MaterialId(u16);

impl MaterialId {
    pub const CONCRETE: MaterialId = MaterialId(0);
    pub const STONE: MaterialId = MaterialId(1);
    pub const WOOD: MaterialId = MaterialId(2);
    pub const IRON: MaterialId = MaterialId(3);
    /// Avatar flesh. Never breaks; laws/0 has no damage.
    pub const FLESH: MaterialId = MaterialId(4);

    pub fn by_name(name: &str) -> Option<MaterialId> {
        MATERIALS
            .iter()
            .position(|m| m.name == name)
            .map(|i| MaterialId(i as u16))
    }

    pub fn props(self) -> &'static Material {
        &MATERIALS[self.0 as usize]
    }
}

impl TryFrom<u16> for MaterialId {
    type Error = &'static str;
    fn try_from(v: u16) -> Result<Self, Self::Error> {
        if (v as usize) < MATERIALS.len() {
            Ok(MaterialId(v))
        } else {
            Err("unknown material id")
        }
    }
}

impl From<MaterialId> for u16 {
    fn from(m: MaterialId) -> u16 {
        m.0
    }
}

#[derive(Debug)]
pub struct Material {
    pub name: &'static str,
    pub density_kg_m3: u64,
    /// Fraction of tangential velocity removed per tick of supported contact, in basis points.
    pub friction_bps: i64,
    /// Contact impulse (N·s) in one tick that fractures a static wall panel of this material.
    /// `None` never breaks.
    pub panel_break_impulse: Option<Fixed>,
    /// Velocity change (m/s) in one tick that fractures a free body of this material. A velocity
    /// change, not an impulse, so heavy chunks do not shatter under their own weight.
    pub body_break_speed: Option<Fixed>,
    pub opaque: bool,
}

pub const MATERIALS: [Material; 5] = [
    Material {
        name: "concrete",
        density_kg_m3: 2_400,
        friction_bps: 1_500,
        panel_break_impulse: Some(Fixed::from_int(300)),
        body_break_speed: Some(Fixed::from_int(7)),
        opaque: true,
    },
    Material {
        name: "stone",
        density_kg_m3: 2_600,
        friction_bps: 1_500,
        panel_break_impulse: Some(Fixed::from_int(2_000)),
        body_break_speed: Some(Fixed::from_int(10)),
        opaque: true,
    },
    Material {
        name: "wood",
        density_kg_m3: 600,
        friction_bps: 1_200,
        panel_break_impulse: Some(Fixed::from_int(250)),
        body_break_speed: Some(Fixed::from_int(6)),
        opaque: true,
    },
    Material {
        name: "iron",
        density_kg_m3: 7_870,
        friction_bps: 800,
        panel_break_impulse: None,
        body_break_speed: None,
        opaque: true,
    },
    Material {
        name: "flesh",
        density_kg_m3: 1_000,
        friction_bps: 2_500,
        panel_break_impulse: None,
        body_break_speed: None,
        opaque: true,
    },
];

// FUTURE: LawModule — deterministic, fuel-metered, float-free WASM creator laws that run
// alongside laws/0. Not part of MVP v0.1.
pub trait LawModule {
    fn id(&self) -> &str;
    fn step(&self, universe: &mut crate::Universe, fuel: u64) -> u64;
}
