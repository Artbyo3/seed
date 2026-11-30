//! Who keeps each cell: a committee of Fabric nodes per cell and epoch, one of which sequences
//! while the others witness.

use seed_core::hash::{hash_canonical, Hash32};
use seed_core::CellId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

/// Members per cell committee: one sequencer and two witnesses.
pub const COMMITTEE_SIZE: usize = 3;

/// A Fabric node's identity: the fingerprint of its ML-DSA-65 key (`seed_chain::node_id`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NodeId(pub Hash32);

impl fmt::Debug for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "node:{}", &self.0.to_hex()[..8])
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// Assigns each cell its committee for an epoch.
// FUTURE: a VRF over the epoch seed would let each node prove its own seat without revealing
// the ranking ahead of time, and keep members anonymous to the players they simulate.
pub trait WitnessCommittee {
    /// Members of `cell`'s committee during `epoch`, best-ranked first.
    fn committee(&self, cell: CellId, epoch: u64) -> Vec<NodeId>;
}

/// Picks which committee member sequences a cell.
// FUTURE: censorship proofs (signed intent receipts a sequencer failed to include) would demote
// a sequencer here before its committee's epoch ends.
pub trait SequencerPolicy {
    fn sequencer(&self, committee: &[NodeId], live: &dyn Fn(NodeId) -> bool) -> Option<NodeId>;
}

/// Ranks every eligible node for each `(cell, epoch)` by a hash of the three and seats the best
/// `COMMITTEE_SIZE`. A node that dies or is ejected leaves the eligible set, so the rest of the
/// ranking moves up one seat; a new epoch re-ranks everyone.
#[derive(Clone, Debug)]
pub struct RankedCommittees {
    pub seed: Hash32,
    pub eligible: BTreeSet<NodeId>,
}

impl WitnessCommittee for RankedCommittees {
    fn committee(&self, cell: CellId, epoch: u64) -> Vec<NodeId> {
        let mut ranked: Vec<(Hash32, NodeId)> = self
            .eligible
            .iter()
            .map(|&n| {
                (
                    hash_canonical("the-seed committee rank v0", &(self.seed, epoch, cell, n)),
                    n,
                )
            })
            .collect();
        ranked.sort();
        ranked
            .into_iter()
            .take(COMMITTEE_SIZE)
            .map(|(_, n)| n)
            .collect()
    }
}

/// The best-ranked live member sequences; the others witness.
#[derive(Clone, Copy, Debug, Default)]
pub struct FirstLive;

impl SequencerPolicy for FirstLive {
    fn sequencer(&self, committee: &[NodeId], live: &dyn Fn(NodeId) -> bool) -> Option<NodeId> {
        committee.iter().copied().find(|&n| live(n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes(n: u8) -> BTreeSet<NodeId> {
        (0..n).map(|i| NodeId(Hash32([i; 32]))).collect()
    }

    #[test]
    fn losing_a_member_moves_the_ranking_up_one_seat() {
        let mut c = RankedCommittees {
            seed: Hash32([1; 32]),
            eligible: nodes(8),
        };
        let before = c.committee(CellId(3), 0);
        assert_eq!(before.len(), COMMITTEE_SIZE);
        c.eligible.remove(&before[0]);
        let after = c.committee(CellId(3), 0);
        assert_eq!(
            after[..2],
            before[1..],
            "the witnesses keep their order and move up"
        );
        assert!(!after.contains(&before[0]));
        assert_ne!(
            (0..8)
                .map(|e| c.committee(CellId(3), e))
                .collect::<BTreeSet<_>>()
                .len(),
            1,
            "epochs rotate the committee"
        );
    }
}
