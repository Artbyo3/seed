//! Wire protocol and post-quantum QUIC transport.
//!
//! TLS 1.3 is restricted to the X25519MLKEM768 hybrid key exchange, so a handshake that cannot
//! do post-quantum key agreement fails instead of downgrading. The TLS certificate is a throwaway:
//! the Fabric proves its identity with its ML-DSA-65 key in the `Challenge`.

use seed_chain::MotorFrame;
use seed_core::{CellId, Hash32, Perception, PlayerId};
use seed_crypto::{VersionedPublicKey, VersionedSignature};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

pub const ALPN: &[u8] = b"seed/0";
pub const CHALLENGE_DOMAIN: &str = "the-seed fabric challenge v0";
pub const JOIN_DOMAIN: &str = "the-seed join v0";
const MAX_MESSAGE: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientMsg {
    Hello {
        pubkey: VersionedPublicKey,
        anchor: Option<String>,
    },
    /// Signature over `(nonce, player)`: proves key possession for this connection only.
    Join {
        signature: VersionedSignature,
    },
    Motor(MotorFrame),
    /// Development-only switch that makes the Fabric sign one dishonest block.
    DebugTamperNextBlock,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerMsg {
    Challenge {
        nonce: u64,
        fabric_key: VersionedPublicKey,
        fabric_sig: VersionedSignature,
    },
    Welcome {
        player: PlayerId,
        session_nonce: u64,
    },
    Denied(String),
    Tick {
        perception: Perception,
        state_root: Hash32,
        block_hash: Hash32,
    },
    Rejected {
        tick: u64,
        reason: String,
    },
    Fraud {
        tick: u64,
        claimed_root: Hash32,
        expected_root: Hash32,
        diverging_cells: Vec<CellId>,
        verified: bool,
    },
}

pub fn handshake_bytes(nonce: u64, player: PlayerId) -> Vec<u8> {
    seed_core::hash::canonical_bytes(&(nonce, player))
}

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    let mut p = rustls::crypto::aws_lc_rs::default_provider();
    p.kx_groups = vec![rustls::crypto::aws_lc_rs::kx_group::X25519MLKEM768];
    Arc::new(p)
}

pub fn server_endpoint(addr: SocketAddr) -> Result<quinn::Endpoint, String> {
    let ck = rcgen::generate_simple_self_signed(vec!["seed-fabric".to_string()])
        .map_err(|e| e.to_string())?;
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(ck.key_pair.serialize_der());
    let mut tls = rustls::ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_single_cert(vec![ck.cert.der().clone()], key.into())
        .map_err(|e| e.to_string())?;
    tls.alpn_protocols = vec![ALPN.to_vec()];
    let crypto =
        quinn::crypto::rustls::QuicServerConfig::try_from(tls).map_err(|e| e.to_string())?;
    quinn::Endpoint::server(quinn::ServerConfig::with_crypto(Arc::new(crypto)), addr)
        .map_err(|e| e.to_string())
}

/// Accepts any certificate but still checks the handshake signature against it. Identity comes
/// from the Fabric's ML-DSA-65 challenge signature, not the WebPKI.
#[derive(Debug)]
struct FabricCert(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for FabricCert {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

pub fn client_endpoint(server: SocketAddr) -> Result<quinn::Endpoint, String> {
    let p = provider();
    let mut tls = rustls::ClientConfig::builder_with_provider(p.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(FabricCert(p)))
        .with_no_client_auth();
    tls.alpn_protocols = vec![ALPN.to_vec()];
    let crypto =
        quinn::crypto::rustls::QuicClientConfig::try_from(tls).map_err(|e| e.to_string())?;
    let bind: SocketAddr = if server.is_ipv6() {
        "[::]:0"
    } else {
        "0.0.0.0:0"
    }
    .parse()
    .unwrap();
    let mut ep = quinn::Endpoint::client(bind).map_err(|e| e.to_string())?;
    ep.set_default_client_config(quinn::ClientConfig::new(Arc::new(crypto)));
    Ok(ep)
}

pub async fn send<T: Serialize>(s: &mut quinn::SendStream, msg: &T) -> Result<(), String> {
    let bytes = postcard::to_allocvec(msg).map_err(|e| e.to_string())?;
    s.write_all(&(bytes.len() as u32).to_le_bytes())
        .await
        .map_err(|e| e.to_string())?;
    s.write_all(&bytes).await.map_err(|e| e.to_string())
}

/// Read one length-prefixed message. With `tap`, the raw bytes are appended to it.
pub async fn recv<T: DeserializeOwned>(
    r: &mut quinn::RecvStream,
    tap: Option<&Mutex<Vec<u8>>>,
) -> Result<T, String> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len).await.map_err(|e| e.to_string())?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_MESSAGE {
        return Err(format!("message of {len} bytes exceeds limit"));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).await.map_err(|e| e.to_string())?;
    if let Some(tap) = tap {
        tap.lock().unwrap().extend_from_slice(&buf);
    }
    postcard::from_bytes(&buf).map_err(|e| e.to_string())
}
