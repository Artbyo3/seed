//! Deterministic PRNG: a BLAKE3 XOF stream addressed by a serializable cursor.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Prng {
    key: [u8; 32],
    cursor: u64,
}

impl Prng {
    pub fn new(seed_material: &[u8]) -> Self {
        Prng {
            key: blake3::derive_key("the-seed prng v0", seed_material),
            cursor: 0,
        }
    }

    pub fn cursor(&self) -> u64 {
        self.cursor
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut reader = blake3::Hasher::new_keyed(&self.key).finalize_xof();
        reader.set_position(self.cursor.wrapping_mul(8));
        let mut buf = [0u8; 8];
        reader.fill(&mut buf);
        self.cursor = self.cursor.wrapping_add(1);
        u64::from_le_bytes(buf)
    }

    /// Uniform in `0..n` (multiply-shift). `n == 0` returns 0.
    pub fn below(&mut self, n: u64) -> u64 {
        ((self.next_u64() as u128 * n as u128) >> 64) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_is_reproducible_and_resumable() {
        let mut a = Prng::new(b"seed");
        let first: Vec<u64> = (0..4).map(|_| a.next_u64()).collect();
        let mut b = Prng::new(b"seed");
        b.next_u64();
        b.next_u64();
        let resumed = b.clone();
        assert_eq!(b.next_u64(), first[2]);
        let mut c = resumed;
        assert_eq!(c.next_u64(), first[2]);
        assert_ne!(Prng::new(b"other").next_u64(), first[0]);
    }
}
