//! The terminal's only connection to a universe: send a motor intent, receive a perception.
//!
//! `Local` hosts the kernel in-process for single-player development (M2) and records a replayable
//! motor log. `Remote` (M4) talks to a Fabric node. The renderer sees only `Perception`s either way.

use seed_chain::{apply_tick, MotorLog, MotorSigner, TickInput};
use seed_core::{CellId, Hash32, MotorIntent, Perception, Universe, Vec3};
use seed_crypto::Keypair;

pub struct LocalLink {
    universe: Universe,
    signer: MotorSigner,
    log: MotorLog,
    spawn: Option<(CellId, Vec3)>,
}

impl LocalLink {
    pub fn new(seed_json: &str, keypair: Keypair) -> Result<Self, String> {
        let seed = seed_format::Seed::from_json(seed_json).map_err(|e| e.to_string())?;
        let grown = seed_gen::grow(&seed).map_err(|e| e.to_string())?;
        let spawn = grown
            .anchors
            .get("room_a_spawn")
            .or_else(|| grown.anchors.values().next())
            .copied();
        Ok(LocalLink {
            universe: grown.universe,
            signer: MotorSigner::new(keypair, 1),
            log: MotorLog {
                seed_json: seed_json.to_string(),
                inputs: Vec::new(),
            },
            spawn,
        })
    }

    pub fn tick(&mut self, intent: MotorIntent) -> Option<Perception> {
        let tick = self.universe.tick + 1;
        let mut input = TickInput {
            tick,
            ..Default::default()
        };
        if let Some((cell, pos)) = self.spawn.take() {
            input.spawns.push(self.signer.spawn(cell, pos));
        } else {
            input.frames.push(self.signer.frame(tick, intent));
        }
        let report = apply_tick(&mut self.universe, &input);
        self.log.inputs.push(input);
        self.universe.perceive(self.signer.player(), Some(&report))
    }

    pub fn state_root(&self) -> Hash32 {
        self.universe.state_root()
    }

    pub fn log(&self) -> &MotorLog {
        &self.log
    }
}
