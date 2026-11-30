//! Headless Nerve Terminal networking: handshake, then one signed motor frame per perceived tick.

use crate::wire::{self, ClientMsg, ServerMsg, CHALLENGE_DOMAIN, JOIN_DOMAIN};
use seed_chain::MotorSigner;
use seed_core::{CellId, Fixed, Hash32, MotorIntent, Perception, PlayerId, Vec2};
use seed_crypto::{verify, Keypair};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientEvent {
    Tick {
        perception: Perception,
        state_root: Hash32,
    },
    Rejected {
        tick: u64,
        reason: String,
    },
    Fraud {
        tick: u64,
        verified: bool,
        diverging_cells: Vec<CellId>,
    },
    Closed(String),
}

/// Debug "Try to Cheat" actions. Each one is a real tampered message on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cheat {
    /// A correctly signed frame asking for 50x sprint effort.
    OverLimitForce,
    /// A frame whose anchor signature was altered.
    BadSignature,
    /// Re-send a frame the Fabric already accepted.
    ReplayFrame,
    /// Ask the Fabric node (dev mode) to sign a block with fudged physics.
    TamperFabric,
}

pub struct ClientHandle {
    pub player: PlayerId,
    pub fabric_key_hash: Hash32,
    intent: Arc<Mutex<MotorIntent>>,
    cheats: mpsc::UnboundedSender<Cheat>,
    pub events: mpsc::UnboundedReceiver<ClientEvent>,
    /// Every byte received after the handshake, when recording is on.
    pub received: Arc<Mutex<Vec<u8>>>,
}

impl ClientHandle {
    pub fn set_intent(&self, intent: MotorIntent) {
        *self.intent.lock().unwrap() = intent;
    }

    pub fn cheat(&self, c: Cheat) {
        let _ = self.cheats.send(c);
    }
}

pub async fn connect(
    server: SocketAddr,
    keypair: Keypair,
    anchor: Option<String>,
    record: bool,
) -> Result<ClientHandle, String> {
    let endpoint = wire::client_endpoint(server)?;
    let conn = endpoint
        .connect(server, "seed-fabric")
        .map_err(|e| e.to_string())?
        .await
        .map_err(|e| e.to_string())?;
    let (mut send, mut recv) = conn.open_bi().await.map_err(|e| e.to_string())?;
    let player = keypair.player_id();

    wire::send(
        &mut send,
        &ClientMsg::Hello {
            pubkey: keypair.public().clone(),
            anchor,
        },
    )
    .await?;
    let ServerMsg::Challenge {
        nonce,
        fabric_key,
        fabric_sig,
    } = wire::recv(&mut recv, None).await?
    else {
        return Err("expected Challenge".into());
    };
    let hs = wire::handshake_bytes(nonce, player);
    verify(&fabric_key, CHALLENGE_DOMAIN, &hs, &fabric_sig)
        .map_err(|e| format!("fabric failed to prove its key: {e}"))?;
    wire::send(
        &mut send,
        &ClientMsg::Join {
            signature: keypair.sign(JOIN_DOMAIN, &hs),
        },
    )
    .await?;
    let session_nonce = match wire::recv(&mut recv, None).await? {
        ServerMsg::Welcome { session_nonce, .. } => session_nonce,
        ServerMsg::Denied(why) => return Err(format!("denied: {why}")),
        other => return Err(format!("unexpected {other:?}")),
    };

    let intent = Arc::new(Mutex::new(MotorIntent::default()));
    let received = Arc::new(Mutex::new(Vec::new()));
    let (cheat_tx, mut cheat_rx) = mpsc::unbounded_channel();
    let (event_tx, events) = mpsc::unbounded_channel();
    let fabric_key_hash = seed_core::hash::hash_canonical("the-seed fabric key v0", &fabric_key);

    let (intent_c, received_c) = (intent.clone(), received.clone());
    tokio::spawn(async move {
        let _endpoint = endpoint; // keep the socket alive for the session
        let mut signer = MotorSigner::new(keypair, session_nonce);
        let mut last_sent = None;
        let tap = record.then_some(&*received_c);
        let reason = loop {
            let msg = match wire::recv::<ServerMsg>(&mut recv, tap).await {
                Ok(m) => m,
                Err(e) => break e,
            };
            let tick = match msg {
                ServerMsg::Tick {
                    perception,
                    state_root,
                    ..
                } => {
                    let t = perception.tick;
                    let _ = event_tx.send(ClientEvent::Tick {
                        perception,
                        state_root,
                    });
                    t
                }
                ServerMsg::Rejected { tick, reason } => {
                    let _ = event_tx.send(ClientEvent::Rejected { tick, reason });
                    continue;
                }
                ServerMsg::Fraud {
                    tick,
                    verified,
                    diverging_cells,
                    ..
                } => {
                    let _ = event_tx.send(ClientEvent::Fraud {
                        tick,
                        verified,
                        diverging_cells,
                    });
                    continue;
                }
                _ => continue,
            };
            let next = tick + 1;
            while let Ok(c) = cheat_rx.try_recv() {
                let forged = match c {
                    Cheat::OverLimitForce => {
                        let i = MotorIntent {
                            locomotion_dir: Vec2::new(Fixed::from_int(50), Fixed::ZERO),
                            ..Default::default()
                        };
                        ClientMsg::Motor(signer.forge(next, i))
                    }
                    Cheat::BadSignature => {
                        let mut f = signer.forge(next, MotorIntent::default());
                        if let Some(sig) = f.epoch_signature.as_mut() {
                            sig.bytes[100] ^= 0x40;
                        }
                        ClientMsg::Motor(f)
                    }
                    Cheat::ReplayFrame => match &last_sent {
                        Some(f) => ClientMsg::Motor(Clone::clone(f)),
                        None => continue,
                    },
                    Cheat::TamperFabric => ClientMsg::DebugTamperNextBlock,
                };
                if wire::send(&mut send, &forged).await.is_err() {
                    break;
                }
            }
            // An honest client signs only legal effort: a frame the Fabric refuses would still
            // advance our hash chain and break every frame after it.
            let frame = signer.frame(next, intent_c.lock().unwrap().clamped());
            last_sent = Some(frame.clone());
            if let Err(e) = wire::send(&mut send, &ClientMsg::Motor(frame)).await {
                break e;
            }
        };
        let _ = event_tx.send(ClientEvent::Closed(reason));
    });

    Ok(ClientHandle {
        player,
        fabric_key_hash,
        intent,
        cheats: cheat_tx,
        events,
        received,
    })
}
