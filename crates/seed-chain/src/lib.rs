//! seed-chain: motor frames, the tick transition, blocks, checkpoints and forensics.

pub mod block;
pub mod cell;
pub mod forensics;
pub mod motor;

use seed_core::{CellId, MotorIntent, PlayerId, StepReport, Universe, Vec3};
use seed_crypto::VersionedPublicKey;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub use block::{
    Block, Divergence, FraudProof, MotorRejection, Producer, Rejection, Session, Sessions, Witness,
};
pub use cell::{
    node_id, rerun, CellBlock, CellFraudProof, CellRejection, CellRun, CellWitness, Crossing,
    Mismatch,
};
pub use motor::{MotorFrame, MotorSigner, EPOCH_TICKS};

/// A host event: a player's avatar enters the world at a spawn anchor. It also opens the
/// player's motor session, so any witness can check `player == H(pubkey)` and verify the chain.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Spawn {
    pub player: PlayerId,
    pub pubkey: VersionedPublicKey,
    pub session_nonce: u64,
    pub cell: CellId,
    pub pos: Vec3,
}

/// Everything that drives one tick from outside the laws: host spawns, then motor frames.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TickInput {
    pub tick: u64,
    pub spawns: Vec<Spawn>,
    /// At most one per player, sorted by player.
    pub frames: Vec<MotorFrame>,
}

impl TickInput {
    pub fn intents(&self) -> BTreeMap<PlayerId, MotorIntent> {
        self.frames.iter().map(|f| (f.player, f.intent)).collect()
    }
}

/// The state transition function: `universe` at `input.tick - 1` becomes `input.tick`.
pub fn apply_tick(u: &mut Universe, input: &TickInput) -> StepReport {
    assert_eq!(
        u.tick + 1,
        input.tick,
        "inputs must be applied in tick order"
    );
    for s in &input.spawns {
        u.spawn_avatar(s.player, s.cell, s.pos);
    }
    u.step(&input.intents())
}

/// A recorded session: the seed it grew from plus every tick's input. Replaying it headlessly
/// reproduces the exact state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MotorLog {
    pub seed_json: String,
    pub inputs: Vec<TickInput>,
}

impl MotorLog {
    pub fn to_bytes(&self) -> Vec<u8> {
        seed_core::hash::canonical_bytes(self)
    }

    pub fn from_bytes(b: &[u8]) -> Result<MotorLog, String> {
        postcard::from_bytes(b).map_err(|e| format!("motor log decode: {e}"))
    }

    /// Apply every input in order to `world`, which must be the world this log's seed grows.
    pub fn replay(&self, world: &seed_format::WorldImage) -> Result<Universe, String> {
        let seed = seed_format::Seed::from_json(&self.seed_json).map_err(|e| e.to_string())?;
        if seed.hash() != world.origin {
            return Err(format!(
                "this log was recorded in \"{}\", not \"{}\"",
                seed.name, world.name
            ));
        }
        world.check_laws()?;
        let mut u = world.universe.clone();
        for input in &self.inputs {
            apply_tick(&mut u, input);
        }
        Ok(u)
    }
}
