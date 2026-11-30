//! seed-format: the kernel's file formats: the `WorldImage` a world boots from and the
//! `seedchk/0` checkpoint. Recipes that make world images (`seed/0`) are userspace, in `seed-gen`.

use seed_core::hash::{canonical_bytes, hash_bytes};
use seed_core::{laws, CellId, Hash32, Universe, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The starting state of a world: what the kernel boots. A generator, an editor or an importer
/// (all userspace) makes it; the kernel never knows how.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldImage {
    pub name: String,
    /// The law version the world runs under, e.g. `laws/0`.
    pub laws: String,
    /// What the world was made from, e.g. its recipe's hash. Every chain in the world starts
    /// from it, so two worlds with the same state but different origins never share a chain.
    pub origin: Hash32,
    pub universe: Universe,
    /// Named places players can enter at.
    pub anchors: BTreeMap<String, (CellId, Vec3)>,
}

impl WorldImage {
    /// Refuse a world written for laws this kernel does not have.
    pub fn check_laws(&self) -> Result<(), String> {
        if self.laws == laws::LAWS_ID {
            Ok(())
        } else {
            Err(format!(
                "world \"{}\" needs {}, this kernel runs {}",
                self.name,
                self.laws,
                laws::LAWS_ID
            ))
        }
    }
}

pub const CHECKPOINT_FORMAT: &str = "seedchk/0";

/// Complete canonical state at `tick`, rebased on `base_seed_hash`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub format: String,
    pub base_seed_hash: Hash32,
    pub universe: Universe,
}

impl Checkpoint {
    pub fn new(base_seed_hash: Hash32, universe: Universe) -> Self {
        Checkpoint {
            format: CHECKPOINT_FORMAT.into(),
            base_seed_hash,
            universe,
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        canonical_bytes(self)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Checkpoint, String> {
        let c: Checkpoint =
            postcard::from_bytes(bytes).map_err(|e| format!("checkpoint decode: {e}"))?;
        if c.format != CHECKPOINT_FORMAT {
            return Err(format!(
                "checkpoint format \"{}\" is not {CHECKPOINT_FORMAT}",
                c.format
            ));
        }
        Ok(c)
    }

    /// Content address: hash of the canonical bytes.
    pub fn address(&self) -> Hash32 {
        hash_bytes("the-seed checkpoint v0", &self.to_bytes())
    }
}
