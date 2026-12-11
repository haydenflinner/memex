//! Zero-config local HTTPS (`--tls self-signed` via `rcgen` + `tokio-rustls`)
//! and PEM certificate loading (`--tls-cert` / `--tls-key`).
//!
//! Zero `laravel::*` imports: all framework coupling stays inside `seam.rs`.

use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::ServerConfig;
use std::io::BufReader;
use std::path::PathBuf;
use std::sync::Arc;
use tokio_rustls::TlsAcceptor;

/// TLS termination configuration for [`crate::WebHost::serve_tls`].
#[derive(Debug, Clone)]
pub enum TlsConfig {
    /// Generate an ephemeral self-signed certificate covering `localhost`,
    /// `127.0.0.1`, `::1`, plus any additional DNS/IP SANs (e.g. LAN hostname or IP).
    SelfSigned { extra_sans: Vec<String> },
    /// Load a PEM certificate chain and private key from disk.
    PemFiles {
        cert_path: PathBuf,
        key_path: PathBuf,
    },
    /// Use in-memory PEM certificate chain and private key bytes.
    PemBytes {
        cert_pem: Vec<u8>,
        key_pem: Vec<u8>,
    },
}

impl TlsConfig {
    pub fn self_signed() -> Self {
        Self::SelfSigned {
            extra_sans: Vec::new(),
        }
    }

    pub fn self_signed_with_sans(extra_sans: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self::SelfSigned {
            extra_sans: extra_sans.into_iter().map(Into::into).collect(),
        }
    }
}

/// Built TLS acceptor plus the leaf/chain PEM (useful for clients/tests trusting self-signed certs).
pub struct BuiltTls {
    pub acceptor: TlsAcceptor,
    pub cert_pem: String,
}

impl BuiltTls {
    pub fn build(cfg: &TlsConfig) -> Result<Self, String> {
        let (cert_pem_bytes, key_pem_bytes) = match cfg {
            TlsConfig::SelfSigned { extra_sans } => {
                let mut sans = vec![
                    "localhost".to_owned(),
                    "127.0.0.1".to_owned(),
                    "::1".to_owned(),
                ];
                for s in extra_sans {
                    let t = s.trim();
                    if !t.is_empty() && !sans.iter().any(|existing| existing == t) {
                        sans.push(t.to_owned());
                    }
                }
                let certified = rcgen::generate_simple_self_signed(sans)
                    .map_err(|e| format!("generate self-signed TLS cert: {e}"))?;
                let cert_pem = certified.cert.pem();
                let key_pem = certified.signing_key.serialize_pem();
                (cert_pem.into_bytes(), key_pem.into_bytes())
            }
            TlsConfig::PemFiles {
                cert_path,
                key_path,
            } => {
                let cert = std::fs::read(cert_path)
                    .map_err(|e| format!("read TLS cert {}: {e}", cert_path.display()))?;
                let key = std::fs::read(key_path)
                    .map_err(|e| format!("read TLS key {}: {e}", key_path.display()))?;
                (cert, key)
            }
            TlsConfig::PemBytes { cert_pem, key_pem } => (cert_pem.clone(), key_pem.clone()),
        };

        let cert_pem_str = String::from_utf8_lossy(&cert_pem_bytes).into_owned();
        let mut cert_reader = BufReader::new(cert_pem_bytes.as_slice());
        let certs: Vec<CertificateDer<'static>> = rustls_pemfile::certs(&mut cert_reader)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("parse TLS cert PEM: {e}"))?;
        if certs.is_empty() {
            return Err("TLS cert PEM contains no certificates".into());
        }

        let mut key_reader = BufReader::new(key_pem_bytes.as_slice());
        let key: PrivateKeyDer<'static> = rustls_pemfile::private_key(&mut key_reader)
            .map_err(|e| format!("parse TLS key PEM: {e}"))?
            .ok_or_else(|| "TLS key PEM contains no private key".to_owned())?;

        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut server_cfg = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| format!("rustls protocol versions: {e}"))?
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .map_err(|e| format!("rustls server config: {e}"))?;
        server_cfg.alpn_protocols = vec![b"http/1.1".to_vec()];

        Ok(Self {
            acceptor: TlsAcceptor::from(Arc::new(server_cfg)),
            cert_pem: cert_pem_str,
        })
    }
}
