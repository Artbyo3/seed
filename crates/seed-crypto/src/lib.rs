//! seed-crypto: versioned, post-quantum signatures and self-sovereign identity.
//!
//! Every key and signature carries a `scheme_id`, so a future scheme (e.g. SLH-DSA) can be
//! added beside ML-DSA-65 without changing any wire type. This crate never touches OS
//! randomness: callers supply key seeds, and signing uses FIPS 204's deterministic variant, so
//! the same key and message always give the same signature bytes.

use core::fmt;
use fips204::ml_dsa_65;
use fips204::traits::{KeyGen, SerDes, Signer as _, Verifier as _};
use seed_core::PlayerId;
use serde::{Deserialize, Serialize};

/// ML-DSA-65 (NIST FIPS 204, security level 3).
pub const SCHEME_ML_DSA_65: u8 = 1;

#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VersionedPublicKey {
    pub scheme_id: u8,
    pub bytes: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VersionedSignature {
    pub scheme_id: u8,
    pub bytes: Vec<u8>,
}

impl fmt::Debug for VersionedPublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "pk(scheme {}, {} bytes)",
            self.scheme_id,
            self.bytes.len()
        )
    }
}

impl fmt::Debug for VersionedSignature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "sig(scheme {}, {} bytes)",
            self.scheme_id,
            self.bytes.len()
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CryptoError {
    UnknownScheme(u8),
    SchemeMismatch,
    MalformedKey,
    MalformedSignature,
    BadSignature,
}

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

impl std::error::Error for CryptoError {}

/// Self-sovereign identity: `blake3(scheme_id || pubkey)`.
pub fn player_id(pk: &VersionedPublicKey) -> PlayerId {
    let mut h = blake3::Hasher::new_derive_key("the-seed player id v0");
    h.update(&[pk.scheme_id]);
    h.update(&pk.bytes);
    PlayerId(*h.finalize().as_bytes())
}

/// A signing identity. `domain` is passed as the FIPS 204 context string, which separates
/// signatures made for different purposes (motor frames, blocks, transfers).
pub struct Keypair {
    sk: ml_dsa_65::PrivateKey,
    public: VersionedPublicKey,
}

impl Keypair {
    /// Derive a keypair from 32 secret bytes.
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        let (pk, sk) = ml_dsa_65::KG::keygen_from_seed(seed);
        Keypair {
            sk,
            public: VersionedPublicKey {
                scheme_id: SCHEME_ML_DSA_65,
                bytes: pk.into_bytes().to_vec(),
            },
        }
    }

    pub fn public(&self) -> &VersionedPublicKey {
        &self.public
    }

    pub fn player_id(&self) -> PlayerId {
        player_id(&self.public)
    }

    pub fn sign(&self, domain: &str, msg: &[u8]) -> VersionedSignature {
        let sig = self
            .sk
            .try_sign_with_seed(&[0u8; 32], msg, domain.as_bytes())
            .expect("context string is short");
        VersionedSignature {
            scheme_id: SCHEME_ML_DSA_65,
            bytes: sig.to_vec(),
        }
    }
}

pub fn verify(
    pk: &VersionedPublicKey,
    domain: &str,
    msg: &[u8],
    sig: &VersionedSignature,
) -> Result<(), CryptoError> {
    if pk.scheme_id != sig.scheme_id {
        return Err(CryptoError::SchemeMismatch);
    }
    match pk.scheme_id {
        SCHEME_ML_DSA_65 => {
            let pk_bytes: [u8; ml_dsa_65::PK_LEN] = pk
                .bytes
                .as_slice()
                .try_into()
                .map_err(|_| CryptoError::MalformedKey)?;
            let sig_bytes: [u8; ml_dsa_65::SIG_LEN] = sig
                .bytes
                .as_slice()
                .try_into()
                .map_err(|_| CryptoError::MalformedSignature)?;
            let key = ml_dsa_65::PublicKey::try_from_bytes(pk_bytes)
                .map_err(|_| CryptoError::MalformedKey)?;
            if key.verify(msg, &sig_bytes, domain.as_bytes()) {
                Ok(())
            } else {
                Err(CryptoError::BadSignature)
            }
        }
        other => Err(CryptoError::UnknownScheme(other)),
    }
}

// FUTURE: WitnessCommittee — VRF-selected, rotating, anonymized witness committees with
// economic slashing. MVP v0.1 runs one neutral Fabric node per test cell.
pub trait WitnessCommittee {
    fn witnesses_for(&self, cell: seed_core::CellId, epoch: u64) -> Vec<VersionedPublicKey>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_verify_and_reject_tampering() {
        let kp = Keypair::from_seed(&[7; 32]);
        assert_eq!(kp.public().bytes.len(), 1952);
        let sig = kp.sign("motor", b"hello");
        assert_eq!(sig.bytes.len(), 3309);
        assert_eq!(sig, kp.sign("motor", b"hello"), "deterministic signing");
        assert_eq!(verify(kp.public(), "motor", b"hello", &sig), Ok(()));
        assert_eq!(
            verify(kp.public(), "motor", b"hellO", &sig),
            Err(CryptoError::BadSignature)
        );
        assert_eq!(
            verify(kp.public(), "block", b"hello", &sig),
            Err(CryptoError::BadSignature)
        );
        let other = Keypair::from_seed(&[8; 32]);
        assert_eq!(
            verify(other.public(), "motor", b"hello", &sig),
            Err(CryptoError::BadSignature)
        );
        assert_ne!(kp.player_id(), other.player_id());
    }
}
