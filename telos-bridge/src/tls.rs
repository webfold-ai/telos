//! TLS for the bridge: rustls with a leaf certificate and key from the estate
//! CA. No plaintext on a non-loopback address, and no listener at all when the
//! certificate cannot be read.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::Arc;

use rustls::ServerConfig;

/// Read a PEM certificate chain and private key and build the server config.
///
/// # Errors
/// A message naming the path and the problem (never the key's contents).
pub fn load(cert: &Path, key: &Path) -> Result<Arc<ServerConfig>, String> {
    // One process-level provider. Feature unification in a workspace can turn on
    // both ring and aws-lc-rs, which rustls refuses to choose between by itself.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut cert_reader = BufReader::new(
        File::open(cert).map_err(|e| format!("certificate {}: {}", cert.display(), e.kind()))?,
    );
    let certs: Vec<rustls::pki_types::CertificateDer<'static>> =
        rustls_pemfile::certs(&mut cert_reader)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| format!("certificate {}: not a PEM certificate chain", cert.display()))?;
    if certs.is_empty() {
        return Err(format!(
            "certificate {}: no certificate in the file",
            cert.display()
        ));
    }
    let mut key_reader = BufReader::new(
        File::open(key).map_err(|e| format!("key {}: {}", key.display(), e.kind()))?,
    );
    let key = rustls_pemfile::private_key(&mut key_reader)
        .map_err(|_| format!("key {}: not a PEM private key", key.display()))?
        .ok_or_else(|| format!("key {}: no private key in the file", key.display()))?;
    ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map(Arc::new)
        .map_err(|e| format!("TLS configuration refused: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_bad_file_is_an_error_naming_the_path() {
        let d = std::env::temp_dir().join(format!("telos-bridge-tls-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let e = load(&d.join("absent.crt"), &d.join("absent.key")).unwrap_err();
        assert!(e.contains("absent.crt"), "{e}");
        let garbage = d.join("garbage.pem");
        std::fs::write(&garbage, b"not a pem").unwrap();
        let e = load(&garbage, &garbage).unwrap_err();
        assert!(e.contains("garbage.pem"), "{e}");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
