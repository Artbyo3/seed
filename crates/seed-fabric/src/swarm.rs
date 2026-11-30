//! The swarm: a Fabric mesh full of headless bot players, a QUIC gateway that lets human
//! terminals join the same world live, and timing of every tick.
//!
//! Bots are ordinary players. Each holds its own ML-DSA-65 identity, sees only its own
//! `Perception`, and sends signed motor frames, so the mesh treats them exactly as it treats a
//! human. Tick time is the Fabric's work alone (`Mesh::tick`): sequencing, the mid-tick exchange,
//! signing, every witness re-run, commit and perceptions. The bots' own thinking and signing are
//! client work, timed separately.

use crate::committee::NodeId;
use crate::mesh::{Mesh, MeshConfig, MeshEvent, NodeFault};
use crate::server::{self, Host};
use crate::wire::ServerMsg;
use rayon::prelude::*;
use seed_chain::{MotorFrame, MotorSigner};
use seed_core::hash::hash_canonical;
use seed_core::{
    state_root_of, CellId, Fixed, MotorIntent, Perception, PlayerId, Prng, Shape, Vec2, Vec3,
};
use seed_crypto::{Keypair, VersionedPublicKey};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

pub const TICK_BUDGET: Duration = Duration::from_micros(16_667);

pub struct SwarmConfig {
    pub seed_json: String,
    pub nodes: usize,
    pub bots: usize,
    pub epoch_ticks: u64,
    pub key_seed: [u8; 32],
    /// `(crash_at, dishonest_at)`: at these ticks the sequencer of the busiest cell crashes
    /// mid-tick, then another signs a dishonest block.
    pub chaos: Option<(u64, u64)>,
}

/// The mesh, as terminals reach it.
pub struct Gateway {
    mesh: Mesh,
    identity: Keypair,
    remotes: BTreeMap<PlayerId, mpsc::UnboundedSender<ServerMsg>>,
    joins: u64,
}

impl Gateway {
    pub fn mesh(&self) -> &Mesh {
        &self.mesh
    }
}

impl Host for Gateway {
    fn identity(&self) -> &Keypair {
        &self.identity
    }

    fn register(
        &mut self,
        player: PlayerId,
        pubkey: VersionedPublicKey,
        nonce: u64,
        anchor: Option<String>,
        tx: mpsc::UnboundedSender<ServerMsg>,
    ) -> Result<(), String> {
        let anchors: Vec<(CellId, Vec3)> = self.mesh.anchors().map(|(_, a)| *a).collect();
        let (cell, pos) = match anchor.and_then(|a| self.mesh.anchor(&a)) {
            Some(a) => a,
            None => anchors[self.joins as usize % anchors.len()],
        };
        // Later arrivals at one anchor stand a little further along the hall.
        let pos = pos + Vec3::from_mm(700 * (self.joins as i64 % 4), 0, 0);
        self.joins += 1;
        let joined = self.mesh.join(pubkey, nonce, cell, pos)?;
        debug_assert_eq!(joined, player);
        self.remotes.insert(player, tx);
        Ok(())
    }

    fn admit(&mut self, player: PlayerId, f: MotorFrame) -> Result<(), String> {
        if f.player != player {
            return Err("frame signed for another player".into());
        }
        self.mesh.submit(f)
    }

    fn tamper(&mut self, player: PlayerId) {
        let node = self
            .mesh
            .cell_of(player)
            .and_then(|c| self.mesh.sequencer(c));
        match node {
            Some(node) if can_lose_a_node(&self.mesh) => {
                self.mesh.set_fault(node, NodeFault::SignDishonestBlock)
            }
            _ => {
                if let Some(tx) = self.remotes.get(&player) {
                    let _ = tx.send(ServerMsg::Rejected {
                        tick: self.mesh.tick_count(),
                        reason: "too few nodes left to eject another and keep full committees"
                            .into(),
                    });
                }
            }
        }
    }

    fn leave(&mut self, player: PlayerId) {
        self.remotes.remove(&player);
    }
}

#[derive(Clone, Copy, Debug)]
enum Plan {
    /// Sprint along the hall into whatever wall is ahead.
    Ram {
        east: bool,
    },
    Roam {
        dir: Vec2,
    },
    /// Walk at the nearest loose object and shove it.
    Shove,
}

struct Bot {
    signer: MotorSigner,
    rng: Prng,
    plan: Plan,
    until: u64,
    anchor_eye: Vec3,
    anchor_tick: u64,
}

impl Bot {
    fn replan(&mut self, tick: u64) {
        let ticks = |rng: &mut Prng, lo: u64, span: u64| lo + rng.below(span);
        let r = self.rng.below(10);
        let (plan, len) = if r < 5 {
            let east = self.rng.below(2) == 0;
            (Plan::Ram { east }, ticks(&mut self.rng, 180, 240))
        } else if r < 8 {
            let x = self.rng.below(2_001) as i64 - 1_000;
            let z = self.rng.below(2_001) as i64 - 1_000;
            let dir = Vec2::new(Fixed::from_milli(x), Fixed::from_milli(z)).clamp_unit();
            (Plan::Roam { dir }, ticks(&mut self.rng, 120, 180))
        } else {
            (Plan::Shove, ticks(&mut self.rng, 120, 120))
        };
        self.plan = plan;
        self.until = tick + len;
    }

    fn think(&mut self, p: &Perception) -> MotorIntent {
        let stuck = p.tick >= self.anchor_tick + 90
            && (p.eye - self.anchor_eye).length() < Fixed::from_milli(100);
        if p.tick >= self.anchor_tick + 90 {
            self.anchor_eye = p.eye;
            self.anchor_tick = p.tick;
        }
        if p.tick >= self.until || (stuck && !matches!(self.plan, Plan::Ram { .. })) {
            self.replan(p.tick);
        }
        let reach = Vec3::from_mm(0, 300, 700);
        let mut intent = MotorIntent {
            right_hand_target: reach,
            jump_effort: if stuck && self.rng.below(8) == 0 {
                Fixed::ONE
            } else {
                Fixed::ZERO
            },
            ..Default::default()
        };
        match self.plan {
            Plan::Ram { east } => {
                let x = if east { Fixed::ONE } else { -Fixed::ONE };
                let z = Fixed::from_milli(self.rng.below(201) as i64 - 100);
                intent.locomotion_dir = Vec2::new(x, z);
            }
            Plan::Roam { dir } => intent.locomotion_dir = effort(dir, 600),
            Plan::Shove => {
                let center = p.eye - Vec3::from_mm(0, 750, 0);
                let target = p
                    .bodies
                    .iter()
                    .filter(|b| b.cell == p.cell && b.shape != Shape::Avatar)
                    .min_by_key(|b| (b.pos - center).length());
                match target {
                    Some(b) => {
                        let to = b.pos - center;
                        intent.locomotion_dir = effort(Vec2::new(to.x, to.z).clamp_unit(), 800);
                        intent.right_hand_target = to;
                    }
                    None => self.replan(p.tick),
                }
            }
        }
        intent.clamped()
    }
}

/// Tick timings and what the mesh did, since the swarm started.
#[derive(Clone, Debug, Default)]
pub struct SwarmStats {
    pub fabric: Vec<Duration>,
    pub bots: Vec<Duration>,
    pub crossings: usize,
    pub cross_node: usize,
    pub fractures: usize,
    pub failovers: usize,
    pub frauds: usize,
    pub ejected: usize,
    pub rotations: usize,
    pub rerun_ticks: usize,
    pub rejected_frames: usize,
}

impl SwarmStats {
    /// The `q` quantile (0..=1) of `samples`, nearest rank.
    pub fn quantile(samples: &[Duration], q: f64) -> Duration {
        if samples.is_empty() {
            return Duration::ZERO;
        }
        let mut s = samples.to_vec();
        s.sort();
        s[((s.len() - 1) as f64 * q).round() as usize]
    }

    /// One line: p50 / p95 / max of Fabric and bot time.
    pub fn timing(&self) -> String {
        let ms = |d: Duration| format!("{:.2} ms", d.as_secs_f64() * 1e3);
        let q = |s: &[Duration], x| ms(Self::quantile(s, x));
        format!(
            "fabric tick p50 {} / p95 {} / max {} (60 Hz budget {}) | bots p50 {} / p95 {} / max {}",
            q(&self.fabric, 0.5),
            q(&self.fabric, 0.95),
            q(&self.fabric, 1.0),
            ms(TICK_BUDGET),
            q(&self.bots, 0.5),
            q(&self.bots, 0.95),
            q(&self.bots, 1.0),
        )
    }

    pub fn activity(&self) -> String {
        format!(
            "{} crossings ({} between nodes), {} fractures, {} failovers, {} fraud proofs, {} ejected, \
             {} rotations, {} ticks re-run, {} frames refused",
            self.crossings,
            self.cross_node,
            self.fractures,
            self.failovers,
            self.frauds,
            self.ejected,
            self.rotations,
            self.rerun_ticks,
            self.rejected_frames
        )
    }
}

pub struct Swarm {
    gateway: Arc<Mutex<Gateway>>,
    bots: Vec<Bot>,
    chaos: Option<(u64, u64)>,
    pub stats: SwarmStats,
    pub nodes: usize,
}

impl Swarm {
    pub fn new(cfg: SwarmConfig) -> Result<Swarm, String> {
        let seed = seed_format::Seed::from_json(&cfg.seed_json).map_err(|e| e.to_string())?;
        let spans = seed.cell_spans();
        let mut mesh = Mesh::new(MeshConfig {
            seed_json: cfg.seed_json.clone(),
            nodes: cfg.nodes,
            epoch_ticks: cfg.epoch_ticks,
            key_seed: cfg.key_seed,
        })?;
        let mut bots = Vec::with_capacity(cfg.bots);
        for i in 0..cfg.bots {
            let k = hash_canonical("the-seed swarm bot key v0", &(cfg.key_seed, i as u64));
            let signer = MotorSigner::new(Keypair::from_seed(&k.0), i as u64 + 1);
            // Bots start spread over every room, two abreast in the clear lane.
            let cell = i % spans.len();
            let slot = (i / spans.len()) as i64;
            let s = spans[cell];
            let x = (s.x0 + 1_500 + slot * 1_300).min(s.x1 - 800);
            let z = if i % 2 == 0 { -500 } else { 500 };
            mesh.join(
                signer.keypair().public().clone(),
                signer.session_nonce(),
                CellId(cell as u32),
                Vec3::from_mm(x, 1_000, z),
            )?;
            let mut bot = Bot {
                signer,
                rng: Prng::new(&k.0),
                plan: Plan::Shove,
                until: 0,
                anchor_eye: Vec3::ZERO,
                anchor_tick: 0,
            };
            bot.replan(0);
            bots.push(bot);
        }
        let identity =
            Keypair::from_seed(&hash_canonical("the-seed swarm gateway key v0", &cfg.key_seed).0);
        Ok(Swarm {
            gateway: Arc::new(Mutex::new(Gateway {
                mesh,
                identity,
                remotes: BTreeMap::new(),
                joins: 0,
            })),
            bots,
            chaos: cfg.chaos,
            stats: SwarmStats::default(),
            nodes: cfg.nodes,
        })
    }

    /// Accept human terminals over post-quantum QUIC on `addr`. Call inside a tokio runtime.
    pub fn listen(&self, addr: SocketAddr) -> Result<SocketAddr, String> {
        server::listen(self.gateway.clone(), addr)
    }

    pub fn bots(&self) -> usize {
        self.bots.len()
    }

    /// Read the mesh between ticks.
    pub fn with_mesh<R>(&self, f: impl FnOnce(&Mesh) -> R) -> R {
        f(&self.gateway.lock().unwrap().mesh)
    }

    /// One tick of the world: the Fabric steps, terminals get their perceptions, bots answer.
    /// Returns human-readable lines for anything notable that happened.
    pub fn step(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        let mut g = self.gateway.lock().unwrap();
        let next = g.mesh.tick_count() + 1;
        if let Some((crash_at, dishonest_at)) = self.chaos {
            for (at, fault) in [
                (crash_at, NodeFault::CrashMidTick),
                (dishonest_at, NodeFault::SignDishonestBlock),
            ] {
                if at == next && !can_lose_a_node(&g.mesh) {
                    lines.push(format!(
                        "tick {next}: chaos skipped: too few nodes left to lose another"
                    ));
                } else if at == next {
                    let (cell, node) = busiest(&g.mesh);
                    g.mesh.set_fault(node, fault);
                    lines.push(format!(
                        "tick {next}: chaos: {node}, sequencer of cell {}, will {}",
                        cell.0,
                        match fault {
                            NodeFault::CrashMidTick => "crash mid-tick",
                            NodeFault::SignDishonestBlock => "sign dishonest blocks",
                        }
                    ));
                }
            }
        }

        let started = Instant::now();
        let report = g.mesh.tick();
        self.stats.fabric.push(started.elapsed());

        let s = &mut self.stats;
        s.crossings += report.crossings;
        s.cross_node += report.cross_node;
        s.fractures += report.fractures;
        s.rerun_ticks += report.attempts as usize - 1;
        let mesh = &g.mesh;
        let root = state_root_of(
            mesh.tick_count(),
            mesh.blocks().values().map(|b| b.cell_state_root),
        );
        let mut notices: Vec<ServerMsg> = Vec::new();
        for e in &report.events {
            match e {
                MeshEvent::Down { node, tick } => {
                    lines.push(format!("tick {tick}: {node} went down mid-tick"))
                }
                MeshEvent::Failover {
                    cell,
                    tick,
                    from,
                    to,
                } => {
                    s.failovers += 1;
                    lines.push(format!(
                        "tick {tick}: cell {} failed over from {from} to witness {to}, no state lost",
                        cell.0
                    ));
                }
                MeshEvent::FraudProven {
                    cell,
                    tick,
                    accused,
                    by,
                    verified_by,
                    mismatch,
                    claimed_root,
                    expected_root,
                } => {
                    s.frauds += 1;
                    lines.push(format!(
                        "tick {tick}: FRAUD: {accused} signed a dishonest block for cell {} ({mismatch:?}); \
                         witness {by} proved it, {verified_by} verified the proof",
                        cell.0
                    ));
                    notices.push(ServerMsg::Fraud {
                        tick: *tick,
                        claimed_root: *claimed_root,
                        expected_root: *expected_root,
                        diverging_cells: vec![*cell],
                        verified: true,
                    });
                }
                MeshEvent::Ejected { node, tick } => {
                    s.ejected += 1;
                    lines.push(format!("tick {tick}: {node} ejected from every committee"));
                }
                MeshEvent::Rotated {
                    epoch,
                    tick,
                    synced,
                } => {
                    s.rotations += 1;
                    lines.push(format!(
                        "tick {tick}: checkpoint, epoch {epoch}: committees re-ranked, {synced} replicas synced"
                    ));
                }
                MeshEvent::Rejected {
                    player,
                    tick,
                    reason,
                } => {
                    s.rejected_frames += 1;
                    if let Some(tx) = g.remotes.get(player) {
                        let _ = tx.send(ServerMsg::Rejected {
                            tick: *tick,
                            reason: reason.clone(),
                        });
                    }
                }
            }
        }
        for (player, tx) in &g.remotes {
            for n in &notices {
                let _ = tx.send(n.clone());
            }
            if let Some(perception) = mesh.perception(*player) {
                let block_hash = mesh.blocks()[&perception.cell].hash();
                let _ = tx.send(ServerMsg::Tick {
                    perception: perception.clone(),
                    state_root: root,
                    block_hash,
                });
            }
        }
        let seen: Vec<Option<Perception>> = self
            .bots
            .iter()
            .map(|b| mesh.perception(b.signer.player()).cloned())
            .collect();
        drop(g);

        let started = Instant::now();
        let frames: Vec<MotorFrame> = self
            .bots
            .par_iter_mut()
            .zip(seen)
            .filter_map(|(bot, p)| {
                let p = p?;
                let intent = bot.think(&p);
                Some(bot.signer.frame(p.tick + 1, intent))
            })
            .collect();
        self.stats.bots.push(started.elapsed());
        let mut g = self.gateway.lock().unwrap();
        for f in frames {
            if let Err(e) = g.mesh.submit(f) {
                lines.push(format!("bot frame refused at the gateway: {e}"));
            }
        }
        lines
    }

    /// Step at `tick_hz` (0: as fast as possible) until `keep_going` says stop. The clock never
    /// waits for a slow tick: if one overruns, the next starts at once.
    pub fn run(&mut self, tick_hz: u64, mut keep_going: impl FnMut(&Swarm, &[String]) -> bool) {
        let period = (tick_hz > 0).then(|| Duration::from_nanos(1_000_000_000 / tick_hz));
        let mut next = Instant::now();
        loop {
            let lines = self.step();
            if !keep_going(self, &lines) {
                return;
            }
            if let Some(p) = period {
                next += p;
                let now = Instant::now();
                if next > now {
                    std::thread::sleep(next - now);
                } else {
                    next = now;
                }
            }
        }
    }

    /// Nodes, seats and players, one line.
    pub fn census(&self) -> String {
        self.with_mesh(|m| {
            let up = m.node_ids().iter().filter(|&&n| m.is_eligible(n)).count();
            format!(
                "tick {} epoch {} | {} players ({} bots) | {}/{} nodes up | {} cells x 3-node committees",
                m.tick_count(),
                m.epoch(),
                m.players(),
                self.bots.len(),
                up,
                m.node_ids().len(),
                m.cells().len()
            )
        })
    }
}

/// `dir` (at most unit length) at `milli` thousandths of full effort.
fn effort(dir: Vec2, milli: i64) -> Vec2 {
    let k = Fixed::from_milli(milli);
    Vec2::new(dir.x * k, dir.y * k)
}

/// Can the mesh lose one more node and still seat a full committee in every cell? Faults are
/// only injected while it can: a cell left with no witness would commit a dishonest block.
fn can_lose_a_node(mesh: &Mesh) -> bool {
    let up = mesh
        .node_ids()
        .into_iter()
        .filter(|&n| mesh.is_eligible(n))
        .count();
    up > crate::committee::COMMITTEE_SIZE
}

/// The cell with the most avatars and the node sequencing it.
fn busiest(mesh: &Mesh) -> (CellId, NodeId) {
    let cell = mesh
        .cells()
        .into_iter()
        .max_by_key(|&c| mesh.blocks().get(&c).map_or(0, |b| b.input.frames.len()))
        .expect("a mesh has cells");
    (cell, mesh.sequencer(cell).expect("a live sequencer"))
}
