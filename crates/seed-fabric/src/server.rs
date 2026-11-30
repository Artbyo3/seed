//! The neutral Fabric node: a continuous 60 Hz clock over a hosted universe.
//!
//! Each tick it applies queued host spawns and one admitted motor frame per player, seals a
//! signed block, has an in-process neutral witness re-execute it, and sends every connected
//! terminal its own `Perception`. The clock never waits for a slow peer: a frame that misses a
//! tick goes into the next one.

use crate::wire::{self, ClientMsg, ServerMsg, CHALLENGE_DOMAIN, JOIN_DOMAIN};
use seed_chain::{Block, MotorFrame, Producer, Rejection, Sessions, Spawn, TickInput, Witness};
use seed_core::{CellId, PlayerId, Universe, Vec3};
use seed_crypto::{player_id, verify, Keypair};
use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

/// Frames a player may have queued ahead of the clock.
const MAX_QUEUED_FRAMES: usize = 30;

struct Node {
    universe: Universe,
    anchors: Vec<(String, (CellId, Vec3))>,
    next_anchor: usize,
    keypair: Keypair,
    producer: Producer,
    witness: Witness,
    admission: Sessions,
    queues: BTreeMap<PlayerId, VecDeque<MotorFrame>>,
    pending_spawns: Vec<Spawn>,
    clients: BTreeMap<PlayerId, mpsc::UnboundedSender<ServerMsg>>,
    tamper_next: bool,
}

pub struct FabricConfig {
    pub seed_json: String,
    /// Secret seed of the node's ML-DSA-65 key.
    pub key_seed: [u8; 32],
    /// Ticks per second. 60 in production; tests may run faster.
    pub tick_hz: u64,
}

pub struct FabricHandle {
    pub addr: SocketAddr,
    pub fabric_key: seed_crypto::VersionedPublicKey,
    node: Arc<Mutex<Node>>,
}

impl FabricHandle {
    pub fn tick(&self) -> u64 {
        self.node.lock().unwrap().universe.tick
    }

    /// The node's state root, for tests and operators.
    pub fn state_root(&self) -> seed_core::Hash32 {
        self.node.lock().unwrap().universe.state_root()
    }
}

/// Grow the seed, bind `addr`, and run the node on the current tokio runtime.
pub async fn start(cfg: FabricConfig, addr: SocketAddr) -> Result<FabricHandle, String> {
    let seed = seed_format::Seed::from_json(&cfg.seed_json).map_err(|e| e.to_string())?;
    let grown = seed_gen::grow(&seed).map_err(|e| e.to_string())?;
    let keypair = Keypair::from_seed(&cfg.key_seed);
    let producer = Producer::new(Keypair::from_seed(&cfg.key_seed), seed.hash());
    let witness = Witness::new(
        grown.universe.clone(),
        seed.hash(),
        producer.public().clone(),
    );
    let fabric_key = producer.public().clone();
    let node = Arc::new(Mutex::new(Node {
        universe: grown.universe,
        anchors: grown.anchors.into_iter().collect(),
        next_anchor: 0,
        keypair,
        producer,
        witness,
        admission: Sessions::default(),
        queues: BTreeMap::new(),
        pending_spawns: Vec::new(),
        clients: BTreeMap::new(),
        tamper_next: false,
    }));

    let endpoint = wire::server_endpoint(addr)?;
    let local = endpoint.local_addr().map_err(|e| e.to_string())?;

    let n = node.clone();
    tokio::spawn(async move {
        while let Some(incoming) = endpoint.accept().await {
            let n = n.clone();
            tokio::spawn(async move {
                if let Err(e) = serve(incoming, n).await {
                    eprintln!("fabric: connection ended: {e}");
                }
            });
        }
    });

    let n = node.clone();
    let period = Duration::from_micros(1_000_000 / cfg.tick_hz.max(1));
    tokio::spawn(async move {
        let mut clock = tokio::time::interval(period);
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            clock.tick().await;
            let outbox = n.lock().unwrap().tick();
            for (tx, msg) in outbox {
                let _ = tx.send(msg);
            }
        }
    });

    Ok(FabricHandle {
        addr: local,
        fabric_key,
        node,
    })
}

impl Node {
    fn tick(&mut self) -> Vec<(mpsc::UnboundedSender<ServerMsg>, ServerMsg)> {
        let input = TickInput {
            tick: self.universe.tick + 1,
            spawns: std::mem::take(&mut self.pending_spawns),
            frames: self
                .queues
                .values_mut()
                .filter_map(VecDeque::pop_front)
                .collect(),
        };
        let (block, report) = self.producer.produce(&mut self.universe, input);
        let mut outbox = Vec::new();

        if std::mem::take(&mut self.tamper_next) {
            let lie = self.fudged(&block);
            if let Err(Rejection::Fraud(proof)) = self.witness.apply(&lie) {
                let verified = proof.verify(&self.witness.state, self.producer.public());
                eprintln!(
                    "witness: FRAUD at tick {} (proof verifies: {verified})",
                    lie.tick
                );
                for tx in self.clients.values() {
                    outbox.push((
                        tx.clone(),
                        ServerMsg::Fraud {
                            tick: lie.tick,
                            claimed_root: lie.state_root,
                            expected_root: proof.expected_root,
                            diverging_cells: proof.diverging_cells(),
                            verified,
                        },
                    ));
                }
            }
        }
        if let Err(e) = self.witness.apply(&block) {
            eprintln!(
                "witness rejected the honest block at tick {}: {e:?}",
                block.tick
            );
        }

        let (state_root, block_hash) = (block.state_root, block.hash());
        for (pid, tx) in &self.clients {
            if let Some(perception) = self.universe.perceive(*pid, Some(&report)) {
                outbox.push((
                    tx.clone(),
                    ServerMsg::Tick {
                        perception,
                        state_root,
                        block_hash,
                    },
                ));
            }
        }
        outbox
    }

    /// A dishonest copy of `block`: the first body of cell 0 is teleported a meter up and the
    /// roots are recomputed to match the lie, then signed with the node's real key.
    fn fudged(&self, block: &Block) -> Block {
        let mut fake = self.universe.clone();
        if let Some(b) = fake
            .cells
            .get_mut(&CellId(0))
            .and_then(|c| c.bodies.first_mut())
        {
            b.pos.y += seed_core::Fixed::ONE;
        }
        let mut lie = block.clone();
        lie.state_root = fake.state_root();
        for (id, root) in fake.cell_roots() {
            if let Some(section) = lie.cells.get_mut(&id) {
                section.cell_state_root = root;
            }
        }
        self.producer.sign(&mut lie);
        lie
    }

    /// Open a session for a newly joined player and queue their avatar's spawn for the next tick.
    fn register(
        &mut self,
        player: PlayerId,
        pubkey: seed_crypto::VersionedPublicKey,
        nonce: u64,
        anchor: Option<String>,
        tx: mpsc::UnboundedSender<ServerMsg>,
    ) -> Result<(), String> {
        if self.clients.contains_key(&player) || self.universe.avatar_of(player).is_some() {
            return Err("this identity is already in the world".into());
        }
        let i = match anchor.and_then(|a| self.anchors.iter().position(|(id, _)| *id == a)) {
            Some(i) => i,
            None => {
                self.next_anchor += 1;
                (self.next_anchor - 1) % self.anchors.len()
            }
        };
        let (cell, pos) = self.anchors[i].1;
        let spawn = Spawn {
            player,
            pubkey,
            session_nonce: nonce,
            cell,
            pos,
        };
        let tick = self.universe.tick + 1;
        self.admission
            .open(&TickInput {
                tick,
                spawns: vec![spawn.clone()],
                frames: vec![],
            })
            .map_err(|e| format!("{e:?}"))?;
        self.pending_spawns.push(spawn);
        self.clients.insert(player, tx);
        Ok(())
    }

    /// Admit one motor frame into the player's queue, or say why not.
    fn admit(&mut self, player: PlayerId, f: MotorFrame) -> Result<(), String> {
        if f.player != player {
            return Err("frame signed for another player".into());
        }
        let q = self.queues.entry(player).or_default();
        if q.len() >= MAX_QUEUED_FRAMES {
            return Err("too many frames queued ahead of the clock".into());
        }
        self.admission.admit(&f).map_err(|e| format!("{e:?}"))?;
        self.queues.entry(player).or_default().push_back(f);
        Ok(())
    }
}

async fn serve(incoming: quinn::Incoming, node: Arc<Mutex<Node>>) -> Result<(), String> {
    let conn = incoming.await.map_err(|e| e.to_string())?;
    let (mut send, mut recv) = conn.accept_bi().await.map_err(|e| e.to_string())?;

    let ClientMsg::Hello { pubkey, anchor } = wire::recv(&mut recv, None).await? else {
        return Err("expected Hello".into());
    };
    let player = player_id(&pubkey);
    let mut nonce_bytes = [0u8; 8];
    getrandom::fill(&mut nonce_bytes).map_err(|e| e.to_string())?;
    let nonce = u64::from_le_bytes(nonce_bytes);
    let challenge = {
        let n = node.lock().unwrap();
        ServerMsg::Challenge {
            nonce,
            fabric_key: n.keypair.public().clone(),
            fabric_sig: n
                .keypair
                .sign(CHALLENGE_DOMAIN, &wire::handshake_bytes(nonce, player)),
        }
    };
    wire::send(&mut send, &challenge).await?;
    let ClientMsg::Join { signature } = wire::recv(&mut recv, None).await? else {
        return Err("expected Join".into());
    };
    if verify(
        &pubkey,
        JOIN_DOMAIN,
        &wire::handshake_bytes(nonce, player),
        &signature,
    )
    .is_err()
    {
        wire::send(
            &mut send,
            &ServerMsg::Denied("join signature invalid".into()),
        )
        .await?;
        return Err("bad join signature".into());
    }

    let (tx, mut rx) = mpsc::unbounded_channel();
    let registered = node
        .lock()
        .unwrap()
        .register(player, pubkey, nonce, anchor, tx.clone());
    if let Err(why) = registered {
        wire::send(&mut send, &ServerMsg::Denied(why.clone())).await?;
        return Err(why);
    }
    wire::send(
        &mut send,
        &ServerMsg::Welcome {
            player,
            session_nonce: nonce,
        },
    )
    .await?;

    let writer = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if wire::send(&mut send, &msg).await.is_err() {
                break;
            }
        }
    });

    let result = loop {
        let msg = match wire::recv::<ClientMsg>(&mut recv, None).await {
            Ok(m) => m,
            Err(e) => break Err(e),
        };
        let mut n = node.lock().unwrap();
        match msg {
            ClientMsg::Motor(f) => {
                let tick = f.tick;
                if let Err(reason) = n.admit(player, f) {
                    let _ = tx.send(ServerMsg::Rejected { tick, reason });
                }
            }
            ClientMsg::DebugTamperNextBlock => n.tamper_next = true,
            other => {
                let _ = tx.send(ServerMsg::Rejected {
                    tick: 0,
                    reason: format!("unexpected {other:?}"),
                });
            }
        }
    };
    node.lock().unwrap().clients.remove(&player);
    writer.abort();
    result
}
