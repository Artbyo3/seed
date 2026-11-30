//! The terminal's only connection to a universe: send a motor intent, receive a perception.
//!
//! `Local` hosts the kernel in-process for single-player development (M2) and records a
//! replayable motor log. `Remote` talks to a Fabric node over post-quantum QUIC (M4). The
//! renderer sees only `Perception`s either way.

use seed_chain::{apply_tick, MotorLog, MotorSigner, TickInput};
use seed_core::{CellId, Hash32, MotorIntent, Perception, Universe, Vec3};
use seed_crypto::Keypair;
use seed_fabric::{Cheat, ClientEvent, ClientHandle};
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::path::Path;

pub struct LocalLink {
    universe: Universe,
    signer: MotorSigner,
    log: MotorLog,
    spawn: Option<(CellId, Vec3)>,
}

pub struct RemoteLink {
    _runtime: tokio::runtime::Runtime,
    client: ClientHandle,
    root: Hash32,
}

pub enum Link {
    Local(Box<LocalLink>),
    Remote(RemoteLink),
}

/// A link plus the notices it raised (rejections, fraud proofs, saves), newest first.
pub struct Connection {
    pub link: Link,
    pub notices: VecDeque<String>,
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

    fn tick(&mut self, intent: MotorIntent) -> Option<Perception> {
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
}

impl RemoteLink {
    pub fn connect(
        addr: SocketAddr,
        keypair: Keypair,
        anchor: Option<String>,
    ) -> Result<Self, String> {
        let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
        let client = runtime.block_on(seed_fabric::connect(addr, keypair, anchor, false))?;
        Ok(RemoteLink {
            _runtime: runtime,
            client,
            root: Hash32::default(),
        })
    }
}

impl Connection {
    pub fn new(link: Link) -> Self {
        Connection {
            link,
            notices: VecDeque::new(),
        }
    }

    fn notice(&mut self, s: String) {
        println!("{s}");
        self.notices.push_front(s);
        self.notices.truncate(5);
    }

    pub fn mode(&self) -> &'static str {
        match self.link {
            Link::Local(_) => "local kernel",
            Link::Remote(_) => "Fabric over PQ-QUIC",
        }
    }

    /// Advance one fixed tick. Returns a perception when a new one arrived.
    pub fn tick(&mut self, intent: MotorIntent) -> Option<Perception> {
        let remote = match &mut self.link {
            Link::Local(l) => return l.tick(intent),
            Link::Remote(r) => r,
        };
        remote.client.set_intent(intent);
        let mut latest = None;
        let mut notes = Vec::new();
        while let Ok(ev) = remote.client.events.try_recv() {
            match ev {
                ClientEvent::Tick { perception, state_root } => {
                    remote.root = state_root;
                    latest = Some(perception);
                }
                ClientEvent::Rejected { tick, reason } => notes.push(format!("REJECTED frame for tick {tick}: {reason}")),
                ClientEvent::Fraud { tick, verified, diverging_cells } => notes.push(format!(
                    "FRAUD PROOF: Fabric block {tick} lied about cells {:?}; proof verifies: {verified}",
                    diverging_cells.iter().map(|c| c.0).collect::<Vec<_>>()
                )),
                ClientEvent::Closed(why) => notes.push(format!("disconnected: {why}")),
            }
        }
        for n in notes {
            self.notice(n);
        }
        latest
    }

    pub fn state_root(&self) -> Hash32 {
        match &self.link {
            Link::Local(l) => l.universe.state_root(),
            Link::Remote(r) => r.root,
        }
    }

    pub fn cheat(&mut self, c: Cheat) {
        match &self.link {
            Link::Remote(r) => {
                r.client.cheat(c);
                self.notice(format!("sent tampered message: {c:?}"));
            }
            Link::Local(_) => self.notice("Try-to-Cheat needs a Fabric: run with --connect".into()),
        }
    }

    pub fn save_log(&mut self, path: &Path) {
        let note = match &self.link {
            Link::Local(l) => {
                let bytes = l.log.to_bytes();
                match std::fs::write(path, &bytes) {
                    Ok(()) => format!(
                        "saved {} ({} ticks, {} bytes). live state_root {}",
                        path.display(),
                        l.log.inputs.len(),
                        bytes.len(),
                        l.universe.state_root()
                    ),
                    Err(e) => format!("could not save {}: {e}", path.display()),
                }
            }
            Link::Remote(_) => "in network mode the Fabric's signed blocks are the record".into(),
        };
        self.notice(note);
    }
}
