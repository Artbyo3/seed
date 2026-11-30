//! Per-cell chains for a world split across many Fabric nodes.
//!
//! Each cell has its own chain of `CellBlock`s, sealed by whichever node sequences that cell.
//! A cell's tick runs in three steps because walls and portals join it to its neighbours. First it
//! moves its bodies and reports the hits on its walls. Then, given its neighbours' hits on the
//! walls they share, it breaks panels and lets bodies leave. Last, it takes in the bodies that
//! arrived. The block records the neighbours' hits and the arrivals it was given, so a witness
//! holding only this cell's previous state can re-run the tick alone and check every output.

use crate::block::{MotorRejection, Session, Sessions};
use crate::TickInput;
use seed_core::hash::{canonical_bytes, hash_canonical, Hash32};
use seed_core::{
    laws, BodyKind, CellId, Impacts, PanelHits, PlayerId, StepReport, Transfer, Universe,
};
use seed_crypto::{verify, Keypair, VersionedPublicKey, VersionedSignature};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const CELL_BLOCK_DOMAIN: &str = "the-seed cell block v0";

/// Fingerprint of a Fabric node's signing key.
pub fn node_id(key: &VersionedPublicKey) -> Hash32 {
    hash_canonical("the-seed node id v0", key)
}

/// A body crossing a portal into a cell sequenced elsewhere. An avatar carries its player's
/// motor session, so their chain of muscle frames continues on the far side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crossing {
    pub transfer: Transfer,
    pub session: Option<(PlayerId, Session)>,
}

/// One cell's block for one tick.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellBlock {
    pub cell: CellId,
    pub tick: u64,
    /// The committee epoch the sequencer signed under.
    pub epoch: u64,
    pub prev_block_hash: Hash32,
    /// Host spawns into this cell and one motor frame per avatar in it, chosen by the sequencer.
    pub input: TickInput,
    /// Each neighbour's hits on the walls it shares with this cell.
    pub neighbor_hits: BTreeMap<CellId, PanelHits>,
    /// Bodies that crossed in from neighbours this tick.
    pub incoming: Vec<Crossing>,
    /// This cell's strongest hit on each of its wall panels.
    pub hits: PanelHits,
    /// Bodies that crossed out to neighbours this tick.
    pub outgoing: Vec<Crossing>,
    pub cell_state_root: Hash32,
    /// `node_id` of the sequencer's key.
    pub sequencer: Hash32,
    pub sig: Option<VersionedSignature>,
}

#[derive(Serialize)]
struct CellBlockBody<'a> {
    cell: CellId,
    tick: u64,
    epoch: u64,
    prev_block_hash: &'a Hash32,
    input: &'a TickInput,
    neighbor_hits: &'a BTreeMap<CellId, PanelHits>,
    incoming: &'a [Crossing],
    hits: &'a PanelHits,
    outgoing: &'a [Crossing],
    cell_state_root: &'a Hash32,
    sequencer: &'a Hash32,
}

impl CellBlock {
    pub fn hash(&self) -> Hash32 {
        hash_canonical(
            "the-seed cell block body v0",
            &CellBlockBody {
                cell: self.cell,
                tick: self.tick,
                epoch: self.epoch,
                prev_block_hash: &self.prev_block_hash,
                input: &self.input,
                neighbor_hits: &self.neighbor_hits,
                incoming: &self.incoming,
                hits: &self.hits,
                outgoing: &self.outgoing,
                cell_state_root: &self.cell_state_root,
                sequencer: &self.sequencer,
            },
        )
    }

    pub fn byte_len(&self) -> usize {
        canonical_bytes(self).len()
    }

    /// Sign as the cell's sequencer.
    pub fn seal(&mut self, key: &Keypair) {
        self.sequencer = node_id(key.public());
        self.sig = Some(key.sign(CELL_BLOCK_DOMAIN, &self.hash().0));
    }

    /// Is this block signed by `key`, the key it names as its sequencer?
    pub fn signed_by(&self, key: &VersionedPublicKey) -> bool {
        self.sequencer == node_id(key)
            && self
                .sig
                .as_ref()
                .is_some_and(|s| verify(key, CELL_BLOCK_DOMAIN, &self.hash().0, s).is_ok())
    }

    /// Does what this block says it received from `neighbor` match what `neighbor`'s block
    /// for the same tick says it sent? Both blocks are signed, so a mismatch is evidence.
    pub fn exchange_matches(&self, neighbor: &CellBlock, shard: &Universe) -> bool {
        let shared: PanelHits = neighbor
            .hits
            .iter()
            .filter(|((w, _), _)| shard.walls.get(w).is_some_and(|w| w.touches(neighbor.cell)))
            .map(|(k, v)| (*k, *v))
            .collect();
        let claimed = self
            .neighbor_hits
            .get(&neighbor.cell)
            .cloned()
            .unwrap_or_default();
        let sent: Vec<&Crossing> = neighbor
            .outgoing
            .iter()
            .filter(|c| c.transfer.to_cell == self.cell)
            .collect();
        let got: Vec<&Crossing> = self
            .incoming
            .iter()
            .filter(|c| c.transfer.from_cell == neighbor.cell)
            .collect();
        neighbor.tick == self.tick && shared == claimed && sent == got
    }
}

/// Why a cell block, or a step of a cell's tick, was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CellRejection {
    BadSignature,
    WrongPrevBlock,
    WrongTick,
    WrongCell,
    Oversized(usize),
    Motor(PlayerId, MotorRejection),
    /// A neighbour hit or arrival that no neighbour of this cell could have sent.
    BadExchange(String),
    Fraud(Box<CellFraudProof>),
}

/// Which output of a re-run tick differs from what the block claims.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mismatch {
    Hits,
    Outgoing,
    StateRoot,
}

/// A self-contained claim that `block`, signed by its sequencer, does not follow under laws/0
/// from the cell state with root `prev_root` and the inputs recorded in the block.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellFraudProof {
    pub block: CellBlock,
    pub prev_root: Hash32,
    pub mismatch: Mismatch,
    pub expected_root: Hash32,
}

impl CellFraudProof {
    /// Anyone holding the cell's previous state (and motor sessions) can check the proof: the
    /// block is really signed by `sequencer`, and re-running it gives a different result.
    pub fn verify(
        &self,
        prev: &Universe,
        sessions: &Sessions,
        sequencer: &VersionedPublicKey,
    ) -> bool {
        if !self.block.signed_by(sequencer) || prev.cell_root(self.block.cell) != self.prev_root {
            return false;
        }
        match rerun(prev, sessions, &self.block) {
            Err(CellRejection::Fraud(p)) => {
                p.mismatch == self.mismatch && p.expected_root == self.expected_root
            }
            _ => false,
        }
    }
}

/// One cell's tick in progress. The sequencer drives it step by step while trading hits and
/// crossings with its neighbours; a witness drives it from the block's recorded exchanges.
#[derive(Clone, Debug)]
pub struct CellRun {
    pub cell: CellId,
    pub shard: Universe,
    pub sessions: Sessions,
    pub input: TickInput,
    hits: PanelHits,
    impacts: Impacts,
    report: StepReport,
}

impl CellRun {
    /// Step 1: open the spawns' sessions, check every motor frame against the sessions of the
    /// players in this cell, place spawned avatars, then push muscles and move bodies. The cell's own wall hits are in `hits()`.
    pub fn start(
        cell: CellId,
        prev: &Universe,
        sessions: &Sessions,
        input: TickInput,
    ) -> Result<CellRun, CellRejection> {
        if input.tick != prev.tick + 1 {
            return Err(CellRejection::WrongTick);
        }
        let mut sessions = sessions.clone();
        let mut shard = prev.clone();
        for s in &input.spawns {
            if s.cell != cell || shard.avatar_of(s.player).is_some() {
                return Err(CellRejection::WrongCell);
            }
        }
        sessions
            .open(&input)
            .map_err(|e| CellRejection::Motor(PlayerId([0; 32]), e))?;
        sessions
            .admit_all(&input)
            .map_err(|(p, e)| CellRejection::Motor(p, e))?;
        for s in &input.spawns {
            shard.spawn_avatar(s.player, s.cell, s.pos);
        }
        let impacts = shard.step_contacts(&input.intents());
        Ok(CellRun {
            cell,
            shard,
            sessions,
            input,
            hits: impacts.panel_hits.clone(),
            impacts,
            report: StepReport::default(),
        })
    }

    /// This cell's own strongest hit on each of its wall panels.
    pub fn hits(&self) -> &PanelHits {
        &self.hits
    }

    /// Step 2: with each neighbour's hits on the walls it shares with this cell, break panels
    /// and bodies and let bodies cross out. Returns the crossings to hand to the neighbours.
    pub fn settle(
        &mut self,
        neighbor_hits: &BTreeMap<CellId, PanelHits>,
    ) -> Result<Vec<Crossing>, CellRejection> {
        let mut impacts = std::mem::take(&mut self.impacts);
        for (&from, hits) in neighbor_hits {
            for ((w, _), hit) in hits {
                let joins =
                    self.shard.walls.get(w).is_some_and(|w| {
                        w.touches(from) && w.touches(self.cell) && from != self.cell
                    });
                if !joins || hit.cell != from {
                    return Err(CellRejection::BadExchange(format!(
                        "cell {} cannot hit wall {} of cell {}",
                        from.0, w.0, self.cell.0
                    )));
                }
            }
            impacts.merge_panel_hits(hits);
        }
        self.report = self.shard.settle(impacts);
        // The shard holds only this cell, so every transfer leaves it.
        let mut out = Vec::new();
        for t in &self.report.transfers {
            let session = match t.entity.kind {
                BodyKind::Avatar(p) => self.sessions.0.remove(&p).map(|s| (p, s)),
                _ => None,
            };
            out.push(Crossing {
                transfer: t.clone(),
                session,
            });
        }
        Ok(out)
    }

    /// Step 3: take in the bodies that crossed into this cell. Returns the cell's new root.
    pub fn finish(&mut self, incoming: &[Crossing]) -> Result<Hash32, CellRejection> {
        for c in incoming {
            let t = &c.transfer;
            let joins = self.shard.walls.values().any(|w| {
                w.touches(t.from_cell) && w.touches(self.cell) && t.from_cell != self.cell
            });
            let avatar = match t.entity.kind {
                BodyKind::Avatar(p) => Some(p),
                _ => None,
            };
            if t.to_cell != self.cell
                || !joins
                || t.arrival_tick != self.shard.tick
                || avatar != c.session.as_ref().map(|(p, _)| *p)
                || self.shard.cells[&self.cell].body(t.entity.id).is_some()
            {
                return Err(CellRejection::BadExchange(format!(
                    "crossing of {:?} into cell {}",
                    t.entity.id, self.cell.0
                )));
            }
            self.shard.receive(std::slice::from_ref(&c.transfer));
            if let Some((p, s)) = &c.session {
                self.sessions.0.insert(*p, s.clone());
            }
        }
        Ok(self.shard.cell_root(self.cell))
    }

    pub fn report(&self) -> &StepReport {
        &self.report
    }
}

/// Re-run `block` on the cell state `prev` with its recorded exchanges. Returns the finished
/// run, or why the block is refused. A wrong output is a `Fraud` with its proof.
pub fn rerun(
    prev: &Universe,
    sessions: &Sessions,
    block: &CellBlock,
) -> Result<CellRun, CellRejection> {
    let size = block.byte_len();
    if size > laws::MAX_BLOCK_BYTES {
        return Err(CellRejection::Oversized(size));
    }
    if block.tick != prev.tick + 1 || block.input.tick != block.tick {
        return Err(CellRejection::WrongTick);
    }
    if !prev.cells.contains_key(&block.cell) {
        return Err(CellRejection::WrongCell);
    }
    let fraud = |run: &CellRun, mismatch| {
        CellRejection::Fraud(Box::new(CellFraudProof {
            block: block.clone(),
            prev_root: prev.cell_root(block.cell),
            mismatch,
            expected_root: run.shard.cell_root(block.cell),
        }))
    };
    let mut run = CellRun::start(block.cell, prev, sessions, block.input.clone())?;
    if run.hits() != &block.hits {
        return Err(fraud(&run, Mismatch::Hits));
    }
    if run.settle(&block.neighbor_hits)? != block.outgoing {
        return Err(fraud(&run, Mismatch::Outgoing));
    }
    if run.finish(&block.incoming)? != block.cell_state_root {
        return Err(fraud(&run, Mismatch::StateRoot));
    }
    Ok(run)
}

/// A witness of one cell: the cell's state, its players' motor sessions, and the chain tip.
#[derive(Clone, Debug)]
pub struct CellWitness {
    pub cell: CellId,
    pub shard: Universe,
    pub sessions: Sessions,
    pub tip: Hash32,
}

impl CellWitness {
    /// Verify that `block` extends this witness's chain and is signed by `sequencer`, then
    /// re-run it. The witness itself is unchanged; `commit` the returned run to advance.
    pub fn check(
        &self,
        block: &CellBlock,
        sequencer: &VersionedPublicKey,
    ) -> Result<CellRun, CellRejection> {
        if block.cell != self.cell {
            return Err(CellRejection::WrongCell);
        }
        if !block.signed_by(sequencer) {
            return Err(CellRejection::BadSignature);
        }
        if block.prev_block_hash != self.tip {
            return Err(CellRejection::WrongPrevBlock);
        }
        rerun(&self.shard, &self.sessions, block)
    }

    pub fn commit(&mut self, run: CellRun, block: &CellBlock) {
        self.shard = run.shard;
        self.sessions = run.sessions;
        self.tip = block.hash();
    }
}
