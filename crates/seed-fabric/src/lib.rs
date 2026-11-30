//! seed-fabric: Fabric nodes (one neutral node, or a mesh of many sharing one world) and the
//! terminal-side network client.

pub mod client;
pub mod committee;
pub mod mesh;
pub mod server;
pub mod swarm;
pub mod wire;

pub use client::{connect, Cheat, ClientEvent, ClientHandle};
pub use committee::{
    FirstLive, NodeId, RankedCommittees, SequencerPolicy, WitnessCommittee, COMMITTEE_SIZE,
};
pub use mesh::{Mesh, MeshConfig, MeshEvent, NodeFault, TickReport};
pub use server::{start, FabricConfig, FabricHandle};
pub use swarm::{Swarm, SwarmConfig, SwarmStats};

// FUTURE: VisibilityLayer — ZK / commit-reveal visibility proofs. MVP v0.1 trusts the neutral
// node to apply `Universe::perceive` honestly.
pub trait VisibilityLayer {
    fn perceive(
        &self,
        u: &seed_core::Universe,
        player: seed_core::PlayerId,
    ) -> Option<seed_core::Perception>;
}
