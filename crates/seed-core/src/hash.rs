//! BLAKE3 content hashing over canonical `postcard` bytes, plus a binary Merkle root.

use core::fmt;
use serde::{Deserialize, Serialize};

/// Versioned scheme tag carried next to every hash on the wire (crypto agility).
pub const HASH_SCHEME_BLAKE3: u8 = 1;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
pub struct Hash32(pub [u8; 32]);

impl Hash32 {
    pub fn to_hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn short(&self) -> String {
        self.to_hex()[..12].to_string()
    }
}

impl fmt::Display for Hash32 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl fmt::Debug for Hash32 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Hash32({})", self.short())
    }
}

/// Canonical byte encoding used for hashing and the wire.
pub fn canonical_bytes<T: Serialize + ?Sized>(v: &T) -> Vec<u8> {
    postcard::to_allocvec(v).expect("postcard serialization of in-memory state cannot fail")
}

/// Domain-separated BLAKE3 over raw bytes.
pub fn hash_bytes(domain: &str, bytes: &[u8]) -> Hash32 {
    let mut h = blake3::Hasher::new_derive_key(domain);
    h.update(bytes);
    Hash32(*h.finalize().as_bytes())
}

/// Domain-separated BLAKE3 over the canonical bytes of `v`.
pub fn hash_canonical<T: Serialize + ?Sized>(domain: &str, v: &T) -> Hash32 {
    hash_bytes(domain, &canonical_bytes(v))
}

/// Binary Merkle root. An odd node at any level is carried up unchanged.
pub fn merkle_root(leaves: &[Hash32]) -> Hash32 {
    if leaves.is_empty() {
        return hash_bytes("the-seed merkle empty v0", &[]);
    }
    let mut level: Vec<Hash32> = leaves.to_vec();
    while level.len() > 1 {
        level = level
            .chunks(2)
            .map(|pair| match pair {
                [a, b] => {
                    let mut h = blake3::Hasher::new_derive_key("the-seed merkle node v0");
                    h.update(&a.0);
                    h.update(&b.0);
                    Hash32(*h.finalize().as_bytes())
                }
                [a] => *a,
                _ => unreachable!(),
            })
            .collect();
    }
    level[0]
}
