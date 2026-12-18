//! `identity.pem`: this device's certificate and private key. The SHA-256
//! fingerprint of the certificate identifies the device, so it is persisted
//! and favorites on other devices keep matching after a restart.

use anyhow::Context;
use localsend::crypto::cert::fingerprint_from_cert_der;
use std::path::Path;

#[derive(Clone)]
pub struct Identity {
    pub cert_pem: String,
    pub key_pem: String,
    pub fingerprint: String,
}

impl Identity {
    /// Loads `identity.pem` from `dir`, generating and saving a fresh
    /// identity when the file does not exist yet.
    pub fn load_or_generate(dir: &Path) -> anyhow::Result<Self> {
        let path = dir.join("identity.pem");
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::from_pem(&text).with_context(|| {
                format!(
                    "Invalid identity file: {} (delete it to generate a new identity; \
                     other devices will then no longer recognize this device as a favorite)",
                    path.display()
                )
            }),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let cert = localsend::crypto::cert::generate_self_signed()?;
                let identity = Self {
                    fingerprint: cert.fingerprint,
                    cert_pem: cert.certificate_pem,
                    key_pem: cert.private_key_pem,
                };
                identity
                    .save(&path)
                    .with_context(|| format!("Could not save {}", path.display()))?;
                Ok(identity)
            }
            Err(err) => Err(err).context(format!("Could not read {}", path.display())),
        }
    }

    /// Parses a certificate and a private key from PEM blocks (in any order,
    /// in one string).
    pub fn from_pem(text: &str) -> anyhow::Result<Self> {
        let blocks = pem::parse_many(text)?;
        let cert = blocks
            .iter()
            .find(|block| block.tag() == "CERTIFICATE")
            .context("missing CERTIFICATE block")?;
        let key = blocks
            .iter()
            .find(|block| block.tag().ends_with("PRIVATE KEY"))
            .context("missing PRIVATE KEY block")?;
        let key_pem = pem::encode(key);
        rcgen::KeyPair::from_pem(&key_pem).context("unusable private key")?;
        Ok(Self {
            fingerprint: fingerprint_from_cert_der(cert.contents()),
            cert_pem: pem::encode(cert),
            key_pem,
        })
    }

    /// Writes the identity to `path`, readable by the owner only. Fails when
    /// the file exists already.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(format!("{}{}", self.cert_pem, self.key_pem).as_bytes())?;
        Ok(())
    }
}
