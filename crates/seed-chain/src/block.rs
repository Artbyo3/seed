//! Signed blocks, motor-frame admission, witness verification and fraud proofs (spec 7.6).
//!
//! One Fabric node produces one block per tick for the cells it hosts. Each block carries the
//! tick's input, each cell's transfers and root, and the overall state root, signed with
//! ML-DSA-65. A witness holding the previous state re-runs the laws. If its roots differ, it
//! emits a `FraudProof` that anyone holding that previous state can check.

use crate::motor::{genesis_hash, MotorFrame, MOTOR_DOMAIN};
use crate::{apply_tick, TickInput};
use seed_core::hash::{hash_canonical, Hash32};
use seed_core::{laws, CellId, EntityId, PlayerId, StepReport, Universe};
use seed_crypto::{player_id, verify, Keypair, VersionedPublicKey, VersionedSignature};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const BLOCK_DOMAIN: &str = "the-seed block v0";

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CellSection {
    pub incoming_transfers: Vec<EntityId>,
    pub outgoing_transfers: Vec<EntityId>,
    pub cell_state_root: Hash32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Block {
    pub tick: u64,
    pub prev_block_hash: Hash32,
    pub input: TickInput,
    pub cells: BTreeMap<CellId, CellSection>,
    pub state_root: Hash32,
    pub producer_sig: Option<VersionedSignature>,
}

#[derive(Serialize)]
struct BlockBody<'a> {
    tick: u64,
    prev_block_hash: &'a Hash32,
    input: &'a TickInput,
    cells: &'a BTreeMap<CellId, CellSection>,
    state_root: &'a Hash32,
}

impl Block {
    pub fn hash(&self) -> Hash32 {
        hash_canonical(
            "the-seed block body v0",
            &BlockBody {
                tick: self.tick,
                prev_block_hash: &self.prev_block_hash,
                input: &self.input,
                cells: &self.cells,
                state_root: &self.state_root,
            },
        )
    }

    pub fn byte_len(&self) -> usize {
        seed_core::hash::canonical_bytes(self).len()
    }

    fn sections(u: &Universe, report: &StepReport) -> BTreeMap<CellId, CellSection> {
        let mut cells: BTreeMap<CellId, CellSection> = u
            .cell_roots()
            .into_iter()
            .map(|(id, root)| {
                (
                    id,
                    CellSection {
                        cell_state_root: root,
                        ..Default::default()
                    },
                )
            })
            .collect();
        for t in &report.transfers {
            cells
                .entry(t.from_cell)
                .or_default()
                .outgoing_transfers
                .push(t.entity.id);
            cells
                .entry(t.to_cell)
                .or_default()
                .incoming_transfers
                .push(t.entity.id);
        }
        cells
    }
}

/// A player's motor session as known to the chain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub pubkey: VersionedPublicKey,
    pub nonce: u64,
    pub last_frame_hash: Hash32,
    pub last_tick: u64,
    /// The first frame of a session must carry an anchor signature.
    pub anchored: bool,
}

/// Why a motor frame was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MotorRejection {
    UnknownPlayer,
    ReplayedOrStaleTick {
        tick: u64,
        last: u64,
    },
    WrongSessionNonce,
    BrokenHashChain,
    MissingAnchorSignature,
    BadSignature,
    TooManyFrames,
    /// Effort outside the muscle law's bounds: a modified client.
    EffortOutOfBounds,
}

/// Registered sessions, updated as blocks are applied.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sessions(pub BTreeMap<PlayerId, Session>);

fn effort_in_bounds(f: &MotorFrame) -> bool {
    let i = &f.intent;
    let unit = |x: seed_core::Fixed| x >= seed_core::Fixed::ZERO && x <= seed_core::Fixed::ONE;
    // Honest clients send efforts inside the muscle law's range (with 1% rounding slack). The
    // kernel would clamp anything else anyway; refusing it marks a tampered client.
    let slack = seed_core::Fixed::from_ratio(101, 100);
    i.locomotion_dir.length() <= slack
        && unit(i.jump_effort)
        && unit(i.left_grip_effort)
        && unit(i.right_grip_effort)
        && i.left_hand_target.length() <= laws::ARM_REACH * slack
        && i.right_hand_target.length() <= laws::ARM_REACH * slack
}

impl Sessions {
    /// Register the sessions a tick's spawns open.
    pub fn open(&mut self, input: &TickInput) -> Result<(), MotorRejection> {
        for s in &input.spawns {
            if player_id(&s.pubkey) != s.player {
                return Err(MotorRejection::UnknownPlayer);
            }
            self.0.insert(
                s.player,
                Session {
                    pubkey: s.pubkey.clone(),
                    nonce: s.session_nonce,
                    last_frame_hash: genesis_hash(s.player, s.session_nonce),
                    last_tick: input.tick,
                    anchored: false,
                },
            );
        }
        Ok(())
    }

    /// Check one frame against its player's session without changing anything.
    pub fn check(&self, f: &MotorFrame) -> Result<(), MotorRejection> {
        let s = self.0.get(&f.player).ok_or(MotorRejection::UnknownPlayer)?;
        if f.tick <= s.last_tick {
            return Err(MotorRejection::ReplayedOrStaleTick {
                tick: f.tick,
                last: s.last_tick,
            });
        }
        if f.session_nonce != s.nonce {
            return Err(MotorRejection::WrongSessionNonce);
        }
        if f.prev_frame_hash != s.last_frame_hash {
            return Err(MotorRejection::BrokenHashChain);
        }
        let needs_anchor = !s.anchored || MotorFrame::is_anchor_tick(f.tick);
        match (&f.epoch_signature, needs_anchor) {
            (None, true) => return Err(MotorRejection::MissingAnchorSignature),
            (Some(sig), _) => verify(&s.pubkey, MOTOR_DOMAIN, &f.hash().0, sig)
                .map_err(|_| MotorRejection::BadSignature)?,
            (None, false) => {}
        }
        if !effort_in_bounds(f) {
            return Err(MotorRejection::EffortOutOfBounds);
        }
        Ok(())
    }

    /// Check one frame and, if valid, advance the player's session past it.
    pub fn admit(&mut self, f: &MotorFrame) -> Result<(), MotorRejection> {
        self.check(f)?;
        let s = self.0.get_mut(&f.player).expect("checked");
        s.last_frame_hash = f.hash();
        s.last_tick = f.tick;
        s.anchored |= f.epoch_signature.is_some();
        Ok(())
    }

    /// Verify and record every frame of a tick: one per player, in player order.
    pub fn admit_all(&mut self, input: &TickInput) -> Result<(), (PlayerId, MotorRejection)> {
        let mut prev: Option<PlayerId> = None;
        for f in &input.frames {
            if prev.is_some_and(|p| p >= f.player) {
                return Err((f.player, MotorRejection::TooManyFrames));
            }
            prev = Some(f.player);
            self.admit(f).map_err(|e| (f.player, e))?;
        }
        Ok(())
    }
}

/// The neutral Fabric node's block producer.
pub struct Producer {
    keypair: Keypair,
    tip: Hash32,
}

impl Producer {
    pub fn new(keypair: Keypair, genesis: Hash32) -> Self {
        Producer {
            keypair,
            tip: genesis,
        }
    }

    pub fn public(&self) -> &VersionedPublicKey {
        self.keypair.public()
    }

    pub fn tip(&self) -> Hash32 {
        self.tip
    }

    /// Apply `input` to `u` and seal the result into a signed block.
    pub fn produce(&mut self, u: &mut Universe, input: TickInput) -> (Block, StepReport) {
        let report = apply_tick(u, &input);
        let mut block = Block {
            tick: u.tick,
            prev_block_hash: self.tip,
            cells: Block::sections(u, &report),
            state_root: u.state_root(),
            input,
            producer_sig: None,
        };
        self.seal(&mut block);
        (block, report)
    }

    /// Sign `block` and make it the new tip.
    pub fn seal(&mut self, block: &mut Block) {
        self.sign(block);
        self.tip = block.hash();
    }

    /// Sign `block` without moving the tip.
    pub fn sign(&self, block: &mut Block) {
        block.producer_sig = Some(self.keypair.sign(BLOCK_DOMAIN, &block.hash().0));
    }
}

/// One diverging field between two states at the same tick.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Divergence {
    pub tick: u64,
    pub cell: Option<CellId>,
    pub entity: Option<EntityId>,
    pub field: String,
    pub expected: String,
    pub claimed: String,
}

/// A self-contained claim that `block`, signed by its producer, does not follow from the
/// state with root `prev_state_root` under laws/0.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FraudProof {
    pub block: Block,
    pub prev_state_root: Hash32,
    pub expected_root: Hash32,
    pub expected_cells: BTreeMap<CellId, Hash32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rejection {
    BadProducerSignature,
    WrongPrevBlock,
    WrongTick,
    Motor(PlayerId, MotorRejection),
    OversizedBlock(usize),
    Fraud(Box<FraudProof>),
}

/// A witness: re-runs the laws on every block it receives.
pub struct Witness {
    pub state: Universe,
    pub sessions: Sessions,
    pub tip: Hash32,
    pub producer: VersionedPublicKey,
}

impl Witness {
    pub fn new(state: Universe, genesis: Hash32, producer: VersionedPublicKey) -> Self {
        Witness {
            state,
            sessions: Sessions::default(),
            tip: genesis,
            producer,
        }
    }

    /// Verify `block` and advance. On any failure the witness state is unchanged.
    pub fn apply(&mut self, block: &Block) -> Result<StepReport, Rejection> {
        let sig = block
            .producer_sig
            .as_ref()
            .ok_or(Rejection::BadProducerSignature)?;
        verify(&self.producer, BLOCK_DOMAIN, &block.hash().0, sig)
            .map_err(|_| Rejection::BadProducerSignature)?;
        if block.prev_block_hash != self.tip {
            return Err(Rejection::WrongPrevBlock);
        }
        if block.tick != self.state.tick + 1 || block.input.tick != block.tick {
            return Err(Rejection::WrongTick);
        }
        let size = block.byte_len();
        if size > laws::MAX_BLOCK_BYTES {
            return Err(Rejection::OversizedBlock(size));
        }
        let mut sessions = self.sessions.clone();
        sessions
            .open(&block.input)
            .map_err(|e| Rejection::Motor(PlayerId([0; 32]), e))?;
        sessions
            .admit_all(&block.input)
            .map_err(|(p, e)| Rejection::Motor(p, e))?;

        let mut next = self.state.clone();
        let report = apply_tick(&mut next, &block.input);
        let expected_root = next.state_root();
        if expected_root != block.state_root || Block::sections(&next, &report) != block.cells {
            return Err(Rejection::Fraud(Box::new(FraudProof {
                block: block.clone(),
                prev_state_root: self.state.state_root(),
                expected_root,
                expected_cells: next.cell_roots(),
            })));
        }
        self.state = next;
        self.sessions = sessions;
        self.tip = block.hash();
        Ok(report)
    }
}

impl FraudProof {
    /// Anyone holding the state with `prev_state_root` can check the proof: the block is really
    /// signed by `producer`, and re-running the laws does not give the root it claims.
    pub fn verify(&self, prev_state: &Universe, producer: &VersionedPublicKey) -> bool {
        let Some(sig) = &self.block.producer_sig else {
            return false;
        };
        if verify(producer, BLOCK_DOMAIN, &self.block.hash().0, sig).is_err()
            || prev_state.state_root() != self.prev_state_root
        {
            return false;
        }
        let mut next = prev_state.clone();
        apply_tick(&mut next, &self.block.input);
        next.state_root() == self.expected_root && self.expected_root != self.block.state_root
    }

    /// Cells whose claimed root differs from the honest re-run.
    pub fn diverging_cells(&self) -> Vec<CellId> {
        self.expected_cells
            .iter()
            .filter(|(id, root)| self.block.cells.get(id).map(|s| &s.cell_state_root) != Some(root))
            .map(|(id, _)| *id)
            .collect()
    }
}
