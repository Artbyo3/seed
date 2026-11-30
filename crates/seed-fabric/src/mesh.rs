//! A Fabric mesh: many independent nodes keeping one multi-cell world.
//!
//! Every cell has a committee of `COMMITTEE_SIZE` nodes. Each member holds a replica of that one
//! cell (its shard, its players' motor sessions, its chain tip, and a mempool of inputs); no node
//! holds a cell it is not seated for, and no player's terminal holds any. Each tick:
//!
//! 1. Each cell's sequencer picks the tick's input from its mempool and moves the cell's bodies.
//! 2. Sequencers trade panel hits with their wall neighbours, break panels, and hand crossing
//!    bodies to the neighbouring sequencer, avatars with their motor sessions.
//! 3. Each sequencer takes in its arrivals and signs the cell's block.
//! 4. Every witness re-runs its cell's block on its own replica and checks the exchange against
//!    the neighbours' signed blocks.
//!
//! The tick commits only when every block is witnessed, so it is atomic across the mesh. If a
//! sequencer crashes mid-tick, or a witness proves a block dishonest, the faulty node leaves the
//! committees, the next-ranked witness (whose replica is identical) takes over, a fresh node is
//! synced into the empty seat, and the tick runs again from the committed state.

use crate::committee::{FirstLive, NodeId, RankedCommittees, SequencerPolicy, WitnessCommittee};
use rayon::prelude::*;
use seed_chain::{
    node_id, CellBlock, CellFraudProof, CellRejection, CellRun, CellWitness, Crossing, Mismatch,
    MotorFrame, MotorRejection, Spawn, TickInput,
};
use seed_core::hash::{canonical_bytes, hash_canonical, Hash32};
use seed_core::{
    state_root_of, BodyKind, CellId, Fixed, PanelHits, Perception, PlayerId, StepReport, Universe,
    Vec3,
};
use seed_crypto::{player_id, Keypair, VersionedPublicKey};
use std::collections::{BTreeMap, VecDeque};

/// Frames a player may have queued ahead of the clock.
const MAX_QUEUED_FRAMES: usize = 30;
/// Motor-frame bytes a sequencer packs into one block. The rest of `MAX_BLOCK_BYTES` is left for
/// hits and crossings; frames over budget wait for the next tick.
const FRAME_BUDGET_BYTES: usize = 40_000;

/// A misbehaviour a node can be told to show (tests and the swarm's chaos schedule).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeFault {
    /// Crash during the next tick it sequences, after moving bodies and before signing.
    CrashMidTick,
    /// On the next tick it sequences, sign dishonest blocks: each claims the root of a state in
    /// which the cell's first body floats a meter higher.
    SignDishonestBlock,
}

pub struct MeshConfig {
    pub seed_json: String,
    pub nodes: usize,
    /// Committees rotate at every multiple of this many ticks (a checkpoint).
    pub epoch_ticks: u64,
    /// Node signing keys are derived from this.
    pub key_seed: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeshEvent {
    /// A node stopped answering mid-tick.
    Down {
        node: NodeId,
        tick: u64,
    },
    /// A cell's sequencer left its committee; the next-ranked witness took over.
    Failover {
        cell: CellId,
        tick: u64,
        from: NodeId,
        to: NodeId,
    },
    /// A witness's fraud proof against a sequencer was verified by a committee member.
    FraudProven {
        cell: CellId,
        tick: u64,
        accused: NodeId,
        by: NodeId,
        verified_by: NodeId,
        mismatch: Mismatch,
        claimed_root: Hash32,
        expected_root: Hash32,
    },
    Ejected {
        node: NodeId,
        tick: u64,
    },
    /// Committees were re-ranked for a new epoch; `synced` replicas were copied to new members.
    Rotated {
        epoch: u64,
        tick: u64,
        synced: usize,
    },
    /// A queued motor frame was refused by the sequencer.
    Rejected {
        player: PlayerId,
        tick: u64,
        reason: String,
    },
}

/// What one committed tick did.
#[derive(Clone, Debug, Default)]
pub struct TickReport {
    pub tick: u64,
    /// 1 unless a crash or a fraud proof forced the tick to run again.
    pub attempts: u32,
    pub crossings: usize,
    /// Crossings between cells sequenced by different nodes.
    pub cross_node: usize,
    pub fractures: usize,
    pub events: Vec<MeshEvent>,
}

#[derive(Clone, Debug, Default)]
struct Mempool {
    spawns: Vec<Spawn>,
    frames: BTreeMap<PlayerId, VecDeque<MotorFrame>>,
}

/// One node's copy of one cell.
#[derive(Clone, Debug)]
struct Replica {
    witness: CellWitness,
    mempool: Mempool,
}

impl Replica {
    /// The next tick's input: every pending spawn and, per player in the cell, the oldest queued
    /// frame that extends their chain, within the block's frame budget.
    fn build_input(&self, tick: u64) -> (TickInput, Vec<(PlayerId, String)>) {
        let mut input = TickInput {
            tick,
            spawns: self.mempool.spawns.clone(),
            frames: Vec::new(),
        };
        let mut refused = Vec::new();
        let mut budget = FRAME_BUDGET_BYTES;
        for (player, queue) in &self.mempool.frames {
            for f in queue {
                match self.witness.sessions.check(f) {
                    Ok(()) => {
                        let size = canonical_bytes(f).len();
                        if size <= budget {
                            budget -= size;
                            input.frames.push(f.clone());
                        }
                        break;
                    }
                    // A refused frame leaves the mempool at the next commit: it is either older
                    // than the player's last frame or loses its tick to the honest frame.
                    Err(e) => refused.push((*player, format!("{e:?}"))),
                }
            }
        }
        (input, refused)
    }
}

struct FabricNode {
    key: Keypair,
    alive: bool,
    ejected: bool,
    fault: Option<NodeFault>,
    replicas: BTreeMap<CellId, Replica>,
}

impl FabricNode {
    fn eligible(&self) -> bool {
        self.alive && !self.ejected
    }
}

/// One cell's tick as its sequencer runs it.
struct Draft {
    cell: CellId,
    seq: NodeId,
    run: CellRun,
    refused: Vec<(PlayerId, String)>,
    neighbor_hits: BTreeMap<CellId, PanelHits>,
    outgoing: Vec<Crossing>,
    block: Option<CellBlock>,
}

enum Fault {
    Crashed(NodeId),
    Fraud {
        cell: CellId,
        accused: NodeId,
        by: NodeId,
        proof: Box<CellFraudProof>,
    },
}

struct Sealed {
    drafts: Vec<Draft>,
    witnessed: Vec<(usize, NodeId, CellRun)>,
}

pub struct Mesh {
    nodes: BTreeMap<NodeId, FabricNode>,
    ranking: RankedCommittees,
    policy: FirstLive,
    seats: BTreeMap<CellId, Vec<NodeId>>,
    neighbors: BTreeMap<CellId, Vec<CellId>>,
    epoch: u64,
    epoch_ticks: u64,
    tick: u64,
    anchors: BTreeMap<String, (CellId, Vec3)>,
    directory: BTreeMap<PlayerId, CellId>,
    /// Each cell's committed chain tip and cell root, which a synced replica must match.
    tips: BTreeMap<CellId, (Hash32, Hash32)>,
    blocks: BTreeMap<CellId, CellBlock>,
    sequencers: BTreeMap<CellId, NodeId>,
    perceptions: BTreeMap<PlayerId, Perception>,
}

impl Mesh {
    pub fn new(cfg: MeshConfig) -> Result<Mesh, String> {
        let seed = seed_format::Seed::from_json(&cfg.seed_json).map_err(|e| e.to_string())?;
        let grown = seed_gen::grow(&seed).map_err(|e| e.to_string())?;
        if cfg.nodes < crate::committee::COMMITTEE_SIZE + 1 {
            return Err(format!(
                "a mesh needs at least {} nodes so a lost member can be replaced",
                crate::committee::COMMITTEE_SIZE + 1
            ));
        }
        let u = grown.universe;
        let nodes: BTreeMap<NodeId, FabricNode> = (0..cfg.nodes as u32)
            .map(|i| {
                let k = hash_canonical("the-seed mesh node key v0", &(cfg.key_seed, i));
                let key = Keypair::from_seed(&k.0);
                let node = FabricNode {
                    key,
                    alive: true,
                    ejected: false,
                    fault: None,
                    replicas: BTreeMap::new(),
                };
                (NodeId(node_id(node.key.public())), node)
            })
            .collect();
        let ranking = RankedCommittees {
            seed: seed.hash(),
            eligible: nodes.keys().copied().collect(),
        };
        let mut mesh = Mesh {
            ranking,
            policy: FirstLive,
            seats: BTreeMap::new(),
            neighbors: u
                .cells
                .keys()
                .map(|&c| {
                    let n = u
                        .walls
                        .values()
                        .filter(|w| w.touches(c))
                        .map(|w| w.other_side(c))
                        .collect();
                    (c, n)
                })
                .collect(),
            epoch: 0,
            epoch_ticks: cfg.epoch_ticks.max(1),
            tick: u.tick,
            anchors: grown.anchors,
            directory: BTreeMap::new(),
            tips: BTreeMap::new(),
            blocks: BTreeMap::new(),
            sequencers: BTreeMap::new(),
            perceptions: BTreeMap::new(),
            nodes,
        };
        for &cell in u.cells.keys() {
            let witness = CellWitness {
                cell,
                shard: u.shard(cell),
                sessions: Default::default(),
                tip: hash_canonical("the-seed cell genesis v0", &(seed.hash(), cell)),
            };
            mesh.tips
                .insert(cell, (witness.tip, witness.shard.cell_root(cell)));
            let seats = mesh.ranking.committee(cell, 0);
            for n in &seats {
                mesh.nodes.get_mut(n).unwrap().replicas.insert(
                    cell,
                    Replica {
                        witness: witness.clone(),
                        mempool: Mempool::default(),
                    },
                );
            }
            mesh.sequencers.insert(cell, seats[0]);
            mesh.seats.insert(cell, seats);
        }
        Ok(mesh)
    }

    pub fn tick_count(&self) -> u64 {
        self.tick
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn node_ids(&self) -> Vec<NodeId> {
        self.nodes.keys().copied().collect()
    }

    pub fn is_eligible(&self, node: NodeId) -> bool {
        self.nodes.get(&node).is_some_and(FabricNode::eligible)
    }

    pub fn cells(&self) -> Vec<CellId> {
        self.seats.keys().copied().collect()
    }

    /// The committee seated for `cell`, sequencer first.
    pub fn committee(&self, cell: CellId) -> &[NodeId] {
        &self.seats[&cell]
    }

    pub fn sequencer(&self, cell: CellId) -> Option<NodeId> {
        self.policy
            .sequencer(&self.seats[&cell], &|n| self.is_eligible(n))
    }

    /// Cells whose replica `node` holds.
    pub fn held_by(&self, node: NodeId) -> Vec<CellId> {
        self.nodes[&node].replicas.keys().copied().collect()
    }

    pub fn anchor(&self, name: &str) -> Option<(CellId, Vec3)> {
        self.anchors.get(name).copied()
    }

    pub fn anchors(&self) -> impl Iterator<Item = (&String, &(CellId, Vec3))> {
        self.anchors.iter()
    }

    /// The cell a player's avatar is in (or is about to spawn into).
    pub fn cell_of(&self, player: PlayerId) -> Option<CellId> {
        self.directory.get(&player).copied()
    }

    pub fn players(&self) -> usize {
        self.directory.len()
    }

    /// The last committed block of every cell.
    pub fn blocks(&self) -> &BTreeMap<CellId, CellBlock> {
        &self.blocks
    }

    /// What `player` perceived at the last committed tick.
    pub fn perception(&self, player: PlayerId) -> Option<&Perception> {
        self.perceptions.get(&player)
    }

    /// The world root, composed from every cell's committed root.
    pub fn state_root(&self) -> Hash32 {
        state_root_of(self.tick, self.tips.values().map(|&(_, root)| root))
    }

    /// Every seated member's root for `cell`, sequencer first.
    pub fn replica_roots(&self, cell: CellId) -> Vec<(NodeId, Hash32)> {
        self.seats[&cell]
            .iter()
            .filter(|n| self.is_eligible(**n))
            .map(|n| {
                let shard = &self.nodes[n].replicas[&cell].witness.shard;
                (*n, shard.cell_root(cell))
            })
            .collect()
    }

    /// Every cell, as its sequencer holds it, gathered into one universe. For tests and tools:
    /// no node of the mesh ever holds this.
    pub fn assemble(&self) -> Universe {
        let mut u = Universe::new();
        u.tick = self.tick;
        for &c in self.seats.keys() {
            let seq = self.sequencers[&c];
            let shard = &self.nodes[&seq].replicas[&c].witness.shard;
            u.cells.insert(c, shard.cells[&c].clone());
            for (id, w) in &shard.walls {
                u.walls.insert(*id, w.clone());
            }
        }
        u
    }

    pub fn set_fault(&mut self, node: NodeId, fault: NodeFault) {
        self.nodes.get_mut(&node).expect("known node").fault = Some(fault);
    }

    /// Take a node offline between ticks, as if its machine lost power.
    pub fn kill(&mut self, node: NodeId) {
        self.nodes.get_mut(&node).expect("known node").alive = false;
    }

    /// Queue a player's avatar to spawn at `pos` in `cell` next tick, opening their motor session.
    pub fn join(
        &mut self,
        pubkey: VersionedPublicKey,
        session_nonce: u64,
        cell: CellId,
        pos: Vec3,
    ) -> Result<PlayerId, String> {
        let player = player_id(&pubkey);
        if self.directory.contains_key(&player) {
            return Err("this identity is already in the world".into());
        }
        let seats = self.seats.get(&cell).ok_or("no such cell")?.clone();
        let spawn = Spawn {
            player,
            pubkey,
            session_nonce,
            cell,
            pos,
        };
        for n in seats {
            if let Some(r) = self
                .nodes
                .get_mut(&n)
                .and_then(|n| n.replicas.get_mut(&cell))
            {
                r.mempool.spawns.push(spawn.clone());
            }
        }
        self.directory.insert(player, cell);
        Ok(player)
    }

    /// Gossip a motor frame to every member of the committee of the player's cell.
    pub fn submit(&mut self, frame: MotorFrame) -> Result<(), String> {
        let cell = *self.directory.get(&frame.player).ok_or("unknown player")?;
        // A frame no newer than the player's last committed one is a replay: refuse it here, as
        // the queue would only drop it silently behind the player's next honest frame.
        let last = self.seats[&cell]
            .iter()
            .find_map(|n| self.nodes[n].replicas.get(&cell))
            .and_then(|r| r.witness.sessions.0.get(&frame.player))
            .map(|s| s.last_tick);
        if let Some(last) = last.filter(|&last| frame.tick <= last) {
            let why = MotorRejection::ReplayedOrStaleTick {
                tick: frame.tick,
                last,
            };
            return Err(format!("{why:?}"));
        }
        for n in self.seats[&cell].clone() {
            let Some(r) = self
                .nodes
                .get_mut(&n)
                .and_then(|n| n.replicas.get_mut(&cell))
            else {
                continue;
            };
            let q = r.mempool.frames.entry(frame.player).or_default();
            if q.len() >= MAX_QUEUED_FRAMES {
                return Err("too many frames queued ahead of the clock".into());
            }
            q.push_back(frame.clone());
        }
        Ok(())
    }

    /// Advance the whole world one tick.
    pub fn tick(&mut self) -> TickReport {
        let t = self.tick + 1;
        let mut report = TickReport {
            tick: t,
            ..Default::default()
        };
        loop {
            report.attempts += 1;
            assert!(
                report.attempts as usize <= self.nodes.len() + 2,
                "tick {t} could not commit"
            );
            self.reseat(t, &mut report.events);
            match self.attempt(t) {
                Ok(sealed) => {
                    self.commit(t, sealed, &mut report);
                    return report;
                }
                Err(Fault::Crashed(node)) => {
                    let n = self.nodes.get_mut(&node).unwrap();
                    n.alive = false;
                    n.fault = None;
                    report.events.push(MeshEvent::Down { node, tick: t });
                }
                Err(Fault::Fraud {
                    cell,
                    accused,
                    by,
                    proof,
                }) => {
                    let key = self.nodes[&accused].key.public().clone();
                    // Any member holding the prior state can check the proof; prefer one other
                    // than the accuser.
                    let mut checkers: Vec<NodeId> = self.seats[&cell]
                        .iter()
                        .copied()
                        .filter(|&n| n != accused && self.is_eligible(n))
                        .collect();
                    checkers.sort_by_key(|&n| n == by);
                    let verified_by = checkers.into_iter().find(|n| {
                        let w = &self.nodes[n].replicas[&cell].witness;
                        proof.verify(&w.shard, &w.sessions, &key)
                    });
                    let verified_by = verified_by.unwrap_or_else(|| {
                        panic!("{by} accused {accused} at tick {t} with a proof no member verifies")
                    });
                    self.nodes.get_mut(&accused).unwrap().ejected = true;
                    report.events.push(MeshEvent::FraudProven {
                        cell,
                        tick: t,
                        accused,
                        by,
                        verified_by,
                        mismatch: proof.mismatch,
                        claimed_root: proof.block.cell_state_root,
                        expected_root: proof.expected_root,
                    });
                    report.events.push(MeshEvent::Ejected {
                        node: accused,
                        tick: t,
                    });
                }
            }
        }
    }

    /// Fill every seat held by a dead or ejected node, and re-rank everything at an epoch
    /// boundary. New members copy a replica from a remaining member and check it against the
    /// cell's committed tip and root.
    fn reseat(&mut self, t: u64, events: &mut Vec<MeshEvent>) {
        let epoch = (t - 1) / self.epoch_ticks;
        let rotate = epoch != self.epoch;
        self.ranking.eligible = self
            .nodes
            .iter()
            .filter(|(_, n)| n.eligible())
            .map(|(&id, _)| id)
            .collect();
        let mut synced = 0;
        for cell in self.cells() {
            let old = self.seats[&cell].clone();
            if !rotate && old.iter().all(|n| self.ranking.eligible.contains(n)) {
                continue;
            }
            let new = self.ranking.committee(cell, epoch);
            let source = *old
                .iter()
                .find(|n| self.ranking.eligible.contains(n))
                .unwrap_or_else(|| panic!("every replica of cell {} is gone", cell.0));
            let replica = self.nodes[&source].replicas[&cell].clone();
            let (tip, root) = self.tips[&cell];
            assert!(
                replica.witness.tip == tip && replica.witness.shard.cell_root(cell) == root,
                "{source} offered a replica of cell {} that does not match its chain",
                cell.0
            );
            for n in &new {
                let holder = self.nodes.get_mut(n).unwrap();
                if let std::collections::btree_map::Entry::Vacant(seat) =
                    holder.replicas.entry(cell)
                {
                    seat.insert(replica.clone());
                    synced += 1;
                }
            }
            for n in old.iter().filter(|n| !new.contains(n)) {
                self.nodes.get_mut(n).unwrap().replicas.remove(&cell);
            }
            let prev = self.sequencers[&cell];
            if !self.ranking.eligible.contains(&prev) && new[0] != prev {
                events.push(MeshEvent::Failover {
                    cell,
                    tick: t,
                    from: prev,
                    to: new[0],
                });
            }
            self.sequencers.insert(cell, new[0]);
            self.seats.insert(cell, new);
        }
        if rotate {
            self.epoch = epoch;
            events.push(MeshEvent::Rotated {
                epoch,
                tick: t,
                synced,
            });
        }
    }

    fn attempt(&self, t: u64) -> Result<Sealed, Fault> {
        let live = |n: NodeId| self.is_eligible(n);
        let seqs: Vec<(CellId, NodeId)> = self
            .seats
            .iter()
            .map(|(&c, seats)| {
                let seq = self
                    .policy
                    .sequencer(seats, &live)
                    .expect("reseat fills seats");
                (c, seq)
            })
            .collect();

        // 1. Inputs, spawns, muscles and contacts.
        let mut drafts: Vec<Draft> = seqs
            .par_iter()
            .map(|&(cell, seq)| {
                let r = &self.nodes[&seq].replicas[&cell];
                let (input, refused) = r.build_input(t);
                let run = CellRun::start(cell, &r.witness.shard, &r.witness.sessions, input)
                    .unwrap_or_else(|e| {
                        panic!("{seq} built an invalid input for cell {}: {e:?}", cell.0)
                    });
                Draft {
                    cell,
                    seq,
                    run,
                    refused,
                    neighbor_hits: BTreeMap::new(),
                    outgoing: Vec::new(),
                    block: None,
                }
            })
            .collect();
        if let Some(d) = drafts
            .iter()
            .find(|d| self.nodes[&d.seq].fault == Some(NodeFault::CrashMidTick))
        {
            return Err(Fault::Crashed(d.seq));
        }

        // 2. Trade panel hits across shared walls; break panels; bodies leave.
        let hits: BTreeMap<CellId, PanelHits> = drafts
            .iter()
            .map(|d| (d.cell, d.run.hits().clone()))
            .collect();
        drafts.par_iter_mut().for_each(|d| {
            let walls = &d.run.shard.walls;
            for &n in &self.neighbors[&d.cell] {
                let shared: PanelHits = hits[&n]
                    .iter()
                    .filter(|((w, _), _)| walls.get(w).is_some_and(|w| w.touches(n)))
                    .map(|(k, v)| (*k, *v))
                    .collect();
                if !shared.is_empty() {
                    d.neighbor_hits.insert(n, shared);
                }
            }
            d.outgoing = d.run.settle(&d.neighbor_hits).unwrap_or_else(|e| {
                panic!("cell {} refused its neighbours' hits: {e:?}", d.cell.0)
            });
        });

        // 3. Hand crossings to their destination; take in arrivals; sign.
        let mut incoming: BTreeMap<CellId, Vec<Crossing>> = BTreeMap::new();
        for d in &drafts {
            for c in &d.outgoing {
                incoming
                    .entry(c.transfer.to_cell)
                    .or_default()
                    .push(c.clone());
            }
        }
        drafts.par_iter_mut().for_each(|d| {
            let arrivals = incoming.get(&d.cell).cloned().unwrap_or_default();
            let root = d
                .run
                .finish(&arrivals)
                .unwrap_or_else(|e| panic!("cell {} refused its arrivals: {e:?}", d.cell.0));
            let node = &self.nodes[&d.seq];
            let mut block = CellBlock {
                cell: d.cell,
                tick: t,
                epoch: self.epoch,
                prev_block_hash: node.replicas[&d.cell].witness.tip,
                input: d.run.input.clone(),
                neighbor_hits: d.neighbor_hits.clone(),
                incoming: arrivals,
                hits: d.run.hits().clone(),
                outgoing: d.outgoing.clone(),
                cell_state_root: root,
                sequencer: Hash32::default(),
                sig: None,
            };
            if node.fault == Some(NodeFault::SignDishonestBlock) {
                block.cell_state_root = lifted_root(&d.run.shard, d.cell);
            }
            block.seal(&node.key);
            d.block = Some(block);
        });

        // 4. Witnesses re-run every block and check it against the neighbours' blocks.
        let by_cell: BTreeMap<CellId, &CellBlock> = drafts
            .iter()
            .map(|d| (d.cell, d.block.as_ref().unwrap()))
            .collect();
        let jobs: Vec<(usize, NodeId)> = drafts
            .iter()
            .enumerate()
            .flat_map(|(i, d)| {
                self.seats[&d.cell]
                    .iter()
                    .filter(move |&&w| w != d.seq && live(w))
                    .map(move |&w| (i, w))
            })
            .collect();
        let checked: Vec<(usize, NodeId, Result<CellRun, CellRejection>)> =
            jobs.par_iter()
                .map(|&(i, w)| {
                    let d = &drafts[i];
                    let block = by_cell[&d.cell];
                    let mine = &self.nodes[&w].replicas[&d.cell].witness;
                    let result = mine.check(block, self.nodes[&d.seq].key.public()).and_then(
                        |run| match self.neighbors[&d.cell]
                            .iter()
                            .find(|n| !block.exchange_matches(by_cell[n], &mine.shard))
                        {
                            Some(n) => Err(CellRejection::BadExchange(format!(
                                "disagrees with cell {}'s signed block",
                                n.0
                            ))),
                            None => Ok(run),
                        },
                    );
                    (i, w, result)
                })
                .collect();
        let mut witnessed = Vec::with_capacity(checked.len());
        for (i, w, result) in checked {
            let d = &drafts[i];
            match result {
                Ok(run) => witnessed.push((i, w, run)),
                Err(CellRejection::Fraud(proof)) => {
                    return Err(Fault::Fraud {
                        cell: d.cell,
                        accused: d.seq,
                        by: w,
                        proof,
                    })
                }
                Err(e) => panic!(
                    "{w} refused {}'s block for cell {} at tick {t} without a fraud proof: {e:?}",
                    d.seq, d.cell.0
                ),
            }
        }
        Ok(Sealed { drafts, witnessed })
    }

    fn commit(&mut self, t: u64, sealed: Sealed, report: &mut TickReport) {
        let Sealed { drafts, witnessed } = sealed;
        let blocks: Vec<CellBlock> = drafts.iter().map(|d| d.block.clone().unwrap()).collect();
        for (i, w, run) in witnessed {
            let block = &blocks[i];
            let r = self
                .nodes
                .get_mut(&w)
                .unwrap()
                .replicas
                .get_mut(&block.cell)
                .unwrap();
            r.witness.commit(run, block);
        }
        let mut reports: BTreeMap<CellId, StepReport> = BTreeMap::new();
        let mut departed: Vec<(CellId, PlayerId, VecDeque<MotorFrame>)> = Vec::new();
        for (d, block) in drafts.into_iter().zip(&blocks) {
            report.fractures += d.run.report().fractures.len();
            reports.insert(d.cell, d.run.report().clone());
            for (player, reason) in d.refused {
                report.events.push(MeshEvent::Rejected {
                    player,
                    tick: t,
                    reason,
                });
            }
            let seq = self.nodes.get_mut(&d.seq).unwrap();
            let r = seq.replicas.get_mut(&d.cell).unwrap();
            r.witness.commit(d.run, block);
            for c in &block.outgoing {
                report.crossings += 1;
                if let BodyKind::Avatar(p) = c.transfer.entity.kind {
                    self.directory.insert(p, c.transfer.to_cell);
                    if let Some(q) = r.mempool.frames.get(&p) {
                        departed.push((c.transfer.to_cell, p, q.clone()));
                    }
                }
                if self.sequencers.get(&c.transfer.to_cell) != Some(&d.seq) {
                    report.cross_node += 1;
                }
            }
            self.tips
                .insert(block.cell, (block.hash(), block.cell_state_root));
            self.sequencers.insert(block.cell, d.seq);
        }

        // Inputs that made it into a block leave every member's mempool; frames of players who
        // crossed out follow them to their new cell's committee.
        for (cell, seats) in &self.seats {
            for n in seats {
                let Some(r) = self.nodes.get_mut(n).and_then(|n| n.replicas.get_mut(cell)) else {
                    continue;
                };
                r.mempool.spawns.clear();
                let sessions = &r.witness.sessions;
                r.mempool.frames.retain(|p, q| match sessions.0.get(p) {
                    Some(s) => {
                        q.retain(|f| f.tick > s.last_tick);
                        true
                    }
                    None => false,
                });
            }
        }
        for (cell, player, frames) in departed {
            for n in self.seats[&cell].clone() {
                let r = self
                    .nodes
                    .get_mut(&n)
                    .unwrap()
                    .replicas
                    .get_mut(&cell)
                    .unwrap();
                let last = r.witness.sessions.0.get(&player).map_or(0, |s| s.last_tick);
                r.mempool
                    .frames
                    .entry(player)
                    .or_default()
                    .extend(frames.iter().filter(|f| f.tick > last).cloned());
            }
        }
        self.blocks = blocks.into_iter().map(|b| (b.cell, b)).collect();
        self.tick = t;
        self.perceive_all(&reports);
    }

    /// Each sequencer builds its players' perceptions from its own cell plus the neighbouring
    /// cells seen through open portals. Nothing crosses a closed wall.
    fn perceive_all(&mut self, reports: &BTreeMap<CellId, StepReport>) {
        let shard = |c: CellId| &self.nodes[&self.sequencers[&c]].replicas[&c].witness.shard;
        let perceptions: Vec<(PlayerId, Perception)> = self
            .seats
            .par_iter()
            .flat_map_iter(|(&cell, _)| {
                let mut view = shard(cell).clone();
                let lit: Vec<CellId> = view
                    .walls
                    .values()
                    .filter(|w| w.open_rects().next().is_some())
                    .map(|w| w.other_side(cell))
                    .collect();
                for other in lit {
                    view.cells.insert(other, shard(other).cells[&other].clone());
                }
                let players: Vec<PlayerId> = view.cells[&cell]
                    .bodies
                    .iter()
                    .filter_map(|b| match b.kind {
                        BodyKind::Avatar(p) => Some(p),
                        _ => None,
                    })
                    .collect();
                let report = &reports[&cell];
                players
                    .into_iter()
                    .filter_map(|p| view.perceive(p, Some(report)).map(|x| (p, x)))
                    .collect::<Vec<_>>()
            })
            .collect();
        self.perceptions = perceptions.into_iter().collect();
    }
}

/// The root of `shard` with `cell`'s first body lifted a meter: what a dishonest sequencer signs.
fn lifted_root(shard: &Universe, cell: CellId) -> Hash32 {
    let mut fake = shard.clone();
    if let Some(b) = fake.cells.get_mut(&cell).and_then(|c| c.bodies.first_mut()) {
        b.pos.y += Fixed::ONE;
    }
    fake.cell_root(cell)
}
