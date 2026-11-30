//! seed-fabric: the neutral Fabric node and the terminal-side network client.

pub mod client;
pub mod server;
pub mod wire;

pub use client::{connect, Cheat, ClientEvent, ClientHandle};
pub use server::{start, FabricConfig, FabricHandle};

// FUTURE: SequencerPolicy — censorship proofs and sequencer rotation. MVP v0.1 runs one
// neutral Fabric node per test cell.
pub trait SequencerPolicy {
    fn may_sequence(&self, node: &seed_crypto::VersionedPublicKey, tick: u64) -> bool;
}

// FUTURE: VisibilityLayer — ZK / commit-reveal visibility proofs. MVP v0.1 trusts the neutral
// node to apply `Universe::perceive` honestly.
pub trait VisibilityLayer {
    fn perceive(
        &self,
        u: &seed_core::Universe,
        player: seed_core::PlayerId,
    ) -> Option<seed_core::Perception>;
}
