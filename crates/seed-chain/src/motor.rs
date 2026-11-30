//! Signed, hash-chained motor frames (spec 7.4).
//!
//! Each frame commits to the previous one through `prev_frame_hash`. One ML-DSA-65 signature per
//! epoch (every `EPOCH_TICKS`, plus the session's first frame) signs the newest frame hash and so
//! the whole chain since the last anchor: about 3.3 KB/s of signatures instead of 200 KB/s.

use seed_core::hash::{hash_canonical, Hash32};
use seed_core::{MotorIntent, PlayerId};
use seed_crypto::{Keypair, VersionedSignature};
use serde::{Deserialize, Serialize};

pub const EPOCH_TICKS: u64 = 60;
pub const MOTOR_DOMAIN: &str = "the-seed motor anchor v0";

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MotorFrame {
    pub tick: u64,
    pub session_nonce: u64,
    pub player: PlayerId,
    pub prev_frame_hash: Hash32,
    pub intent: MotorIntent,
    /// Present on epoch anchor ticks and on the session's first frame.
    pub epoch_signature: Option<VersionedSignature>,
}

#[derive(Serialize)]
struct FrameBody<'a> {
    tick: u64,
    session_nonce: u64,
    player: &'a PlayerId,
    prev_frame_hash: &'a Hash32,
    intent: &'a MotorIntent,
}

impl MotorFrame {
    /// Hash of everything except the signature. The next frame links to this.
    pub fn hash(&self) -> Hash32 {
        hash_canonical(
            "the-seed motor frame v0",
            &FrameBody {
                tick: self.tick,
                session_nonce: self.session_nonce,
                player: &self.player,
                prev_frame_hash: &self.prev_frame_hash,
                intent: &self.intent,
            },
        )
    }

    pub fn is_anchor_tick(tick: u64) -> bool {
        tick.is_multiple_of(EPOCH_TICKS)
    }
}

/// Genesis link for a session: binds the chain to the player and the handshake nonce.
pub fn genesis_hash(player: PlayerId, session_nonce: u64) -> Hash32 {
    hash_canonical("the-seed motor genesis v0", &(player, session_nonce))
}

/// Client-side producer of a player's motor chain.
pub struct MotorSigner {
    keypair: Keypair,
    session_nonce: u64,
    last_hash: Hash32,
    started: bool,
}

impl MotorSigner {
    pub fn new(keypair: Keypair, session_nonce: u64) -> Self {
        let last_hash = genesis_hash(keypair.player_id(), session_nonce);
        MotorSigner {
            keypair,
            session_nonce,
            last_hash,
            started: false,
        }
    }

    pub fn player(&self) -> PlayerId {
        self.keypair.player_id()
    }

    pub fn keypair(&self) -> &Keypair {
        &self.keypair
    }

    pub fn session_nonce(&self) -> u64 {
        self.session_nonce
    }

    /// The spawn event that opens this signer's session.
    pub fn spawn(&self, cell: seed_core::CellId, pos: seed_core::Vec3) -> crate::Spawn {
        crate::Spawn {
            player: self.player(),
            pubkey: self.keypair.public().clone(),
            session_nonce: self.session_nonce,
            cell,
            pos,
        }
    }

    /// A signed frame that extends the chain but is not recorded as sent: the chain continues
    /// from the previous frame. Used by debug cheat buttons to put a tampered frame on the wire.
    pub fn forge(&self, tick: u64, intent: MotorIntent) -> MotorFrame {
        let mut f = MotorFrame {
            tick,
            session_nonce: self.session_nonce,
            player: self.player(),
            prev_frame_hash: self.last_hash,
            intent,
            epoch_signature: None,
        };
        f.epoch_signature = Some(self.keypair.sign(MOTOR_DOMAIN, &f.hash().0));
        f
    }

    pub fn frame(&mut self, tick: u64, intent: MotorIntent) -> MotorFrame {
        let mut f = MotorFrame {
            tick,
            session_nonce: self.session_nonce,
            player: self.player(),
            prev_frame_hash: self.last_hash,
            intent,
            epoch_signature: None,
        };
        let h = f.hash();
        if !self.started || MotorFrame::is_anchor_tick(tick) {
            f.epoch_signature = Some(self.keypair.sign(MOTOR_DOMAIN, &h.0));
            self.started = true;
        }
        self.last_hash = h;
        f
    }
}
