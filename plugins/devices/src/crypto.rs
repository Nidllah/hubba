//! Keys, fingerprints, pairing codes and TLS settings.
//!
//! Every hubba install makes one key pair and a self-signed certificate the first time it
//! runs. The SHA-256 of that certificate is the device's id ("fingerprint"): nobody can
//! claim another device's id without its private key, because TLS proves key ownership.
//!
//! Trust is decided by us, not by TLS: the TLS layer accepts any certificate (so that
//! unknown devices can connect to *ask* for pairing), but the handshake signatures are
//! verified properly. After the handshake the service looks up the peer's fingerprint
//! and only lets paired devices do anything beyond pairing.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{DigitallySignedStruct, DistinguishedName, SignatureScheme};
use serde::{Deserialize, Serialize};

/// What is saved in `identity.json`. The private key never leaves this computer.
#[derive(Serialize, Deserialize, Default, Clone)]
pub struct IdentityFile {
    #[serde(default)]
    pub cert_hex: String,
    #[serde(default)]
    pub key_hex: String,
}

/// This computer's certificate and key, ready for TLS.
#[derive(Clone)]
pub struct Identity {
    pub cert: CertificateDer<'static>,
    key_pkcs8: Vec<u8>,
    /// SHA-256 of the certificate, lowercase hex (64 chars). The device id.
    pub fingerprint: String,
}

impl Identity {
    /// Create a brand new identity.
    pub fn generate() -> Result<Self, String> {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
            .map_err(|e| format!("could not make a key: {e}"))?;
        let mut params =
            rcgen::CertificateParams::new(Vec::<String>::new()).map_err(|e| e.to_string())?;
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "hubba device");
        params
            .distinguished_name
            .push(rcgen::DnType::OrganizationName, "hubba");
        let mut serial = [0u8; 16];
        fill_random(&mut serial)?;
        serial[0] &= 0x7f;
        params.serial_number = Some(rcgen::SerialNumber::from_slice(&serial));
        // rcgen's default validity (1975..4096) means the certificate never expires,
        // which is what we want: the fingerprint is the device's identity for good.
        let cert = params
            .self_signed(&key)
            .map_err(|e| format!("could not make a certificate: {e}"))?;
        Ok(Self::from_parts(cert.der().to_vec(), key.serialize_der()))
    }

    fn from_parts(cert: Vec<u8>, key_pkcs8: Vec<u8>) -> Self {
        let fingerprint = fingerprint(&cert);
        Self {
            cert: CertificateDer::from(cert),
            key_pkcs8,
            fingerprint,
        }
    }

    pub fn to_file(&self) -> IdentityFile {
        IdentityFile {
            cert_hex: hex(self.cert.as_ref()),
            key_hex: hex(&self.key_pkcs8),
        }
    }

    /// Load a saved identity. `None` if the file is empty or damaged.
    pub fn from_file(f: &IdentityFile) -> Option<Self> {
        let cert = unhex(&f.cert_hex)?;
        let key = unhex(&f.key_hex)?;
        if cert.is_empty() || key.is_empty() {
            return None;
        }
        // Make sure the key actually loads before trusting the file.
        rcgen::KeyPair::try_from(key.as_slice()).ok()?;
        Some(Self::from_parts(cert, key))
    }

    fn key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key_pkcs8.clone()))
    }
}

pub fn fill_random(buf: &mut [u8]) -> Result<(), String> {
    use aws_lc_rs::rand::SecureRandom;
    aws_lc_rs::rand::SystemRandom::new()
        .fill(buf)
        .map_err(|_| "no random numbers available".to_string())
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let d = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, data);
    let mut out = [0u8; 32];
    out.copy_from_slice(d.as_ref());
    out
}

pub fn fingerprint(cert_der: &[u8]) -> String {
    hex(&sha256(cert_der))
}

/// Length of the random numbers each side adds to a pairing (see [`pairing_code`]).
pub const PAIR_NONCE: usize = 32;

/// A fresh random number for one pairing.
pub fn pair_nonce() -> Result<[u8; PAIR_NONCE], String> {
    let mut n = [0u8; PAIR_NONCE];
    fill_random(&mut n)?;
    Ok(n)
}

/// The "sealed envelope" for a pairing random number: the side that starts a pairing
/// sends this first and only shows the number itself after it has the other side's.
pub fn pair_commit(nonce: &[u8]) -> String {
    let mut data = b"hubba-pair-commit-v2:".to_vec();
    data.extend_from_slice(nonce);
    hex(&sha256(&data))
}

/// The code both screens show while pairing, e.g. "482 913".
///
/// Made from the encrypted connection itself (`channel`, the same on both ends of one
/// TLS session and different on each side of someone in the middle), both devices'
/// ids and a random number from each side. The side that starts commits to its
/// number ([`pair_commit`]) before it sees the other's, so nobody in between can try
/// numbers until the two screens happen to agree: one guess per pairing, a one in a
/// million chance.
pub fn pairing_code(channel: &[u8], a: (&str, &[u8]), b: (&str, &[u8])) -> String {
    let (lo, hi) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    let mut data = b"hubba-pair-v2:".to_vec();
    for part in [channel, lo.0.as_bytes(), lo.1, hi.0.as_bytes(), hi.1] {
        data.extend_from_slice(&(part.len() as u32).to_be_bytes());
        data.extend_from_slice(part);
    }
    let digest = sha256(&data);
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest[..8]);
    let n = u64::from_be_bytes(first) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

/// A short, readable form of a fingerprint for the UI ("a1b2·c3d4").
pub fn short_id(fp: &str) -> String {
    let f = fp.get(..8).unwrap_or(fp);
    format!("{}·{}", &f[..f.len().min(4)], f.get(4..).unwrap_or(""))
}

pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(DIGITS[(b >> 4) as usize] as char);
        s.push(DIGITS[(b & 15) as usize] as char);
    }
    s
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

/// Accepts any certificate but checks that the peer really owns its key.
/// Who may do what is decided afterwards from the fingerprint (see module docs).
#[derive(Debug)]
struct AnyPeer {
    provider: Arc<CryptoProvider>,
    /// Hang up on every other device, before telling it who we are.
    only: Option<String>,
}

impl AnyPeer {
    fn tls12(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn tls13(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

impl ServerCertVerifier for AnyPeer {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        match &self.only {
            Some(id) if fingerprint(end_entity) != *id => Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            )),
            _ => Ok(ServerCertVerified::assertion()),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.tls12(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.tls13(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes()
    }
}

impl ClientCertVerifier for AnyPeer {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.tls12(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.tls13(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes()
    }
}

/// TLS settings for both directions. Only TLS 1.3, both sides show a certificate.
pub struct TlsConfigs {
    pub client: Arc<rustls::ClientConfig>,
    pub server: Arc<rustls::ServerConfig>,
}

impl TlsConfigs {
    pub fn new(id: &Identity) -> Result<Self, String> {
        let provider = provider();
        let verifier = Arc::new(AnyPeer {
            provider: provider.clone(),
            only: None,
        });
        let client = rustls::ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|e| e.to_string())?
            .dangerous()
            .with_custom_certificate_verifier(verifier.clone())
            .with_client_auth_cert(vec![id.cert.clone()], id.key())
            .map_err(|e| e.to_string())?;
        let server = rustls::ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|e| e.to_string())?
            .with_client_cert_verifier(verifier)
            .with_single_cert(vec![id.cert.clone()], id.key())
            .map_err(|e| e.to_string())?;
        Ok(Self {
            client: Arc::new(client),
            server: Arc::new(server),
        })
    }

    /// To connect to one device we know. Whoever else answers there gets nothing: our own
    /// certificate (which is always the same, so it tells who we are) and our name are
    /// only sent after the other side has shown the certificate of `id` and proved that
    /// it has its key.
    pub fn client_for(&self, id: &str) -> Arc<rustls::ClientConfig> {
        let mut config = (*self.client).clone();
        config
            .dangerous()
            .set_certificate_verifier(Arc::new(AnyPeer {
                provider: provider(),
                only: Some(id.to_owned()),
            }));
        // Always the whole handshake, so it is checked every time.
        config.resumption = rustls::client::Resumption::disabled();
        Arc::new(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_roundtrip() {
        let id = Identity::generate().unwrap();
        assert_eq!(id.fingerprint.len(), 64);
        let back = Identity::from_file(&id.to_file()).unwrap();
        assert_eq!(back.fingerprint, id.fingerprint);
        assert!(Identity::from_file(&IdentityFile::default()).is_none());
        TlsConfigs::new(&back).unwrap();
    }

    /// Runs a handshake in memory. Returns the certificate the server got to see, and
    /// whether the client was content.
    fn meet(client: Arc<rustls::ClientConfig>, server: &TlsConfigs) -> (Option<String>, bool) {
        let name = ServerName::try_from("192.168.1.20").unwrap();
        let mut c = rustls::ClientConnection::new(client, name).unwrap();
        let mut s = rustls::ServerConnection::new(server.server.clone()).unwrap();
        for _ in 0..5 {
            let mut wire = Vec::new();
            while c.wants_write() {
                c.write_tls(&mut wire).unwrap();
            }
            let mut wire = &wire[..];
            while !wire.is_empty() && s.read_tls(&mut wire).is_ok() {
                let _ = s.process_new_packets();
            }
            let mut wire = Vec::new();
            while s.wants_write() {
                s.write_tls(&mut wire).unwrap();
            }
            let mut wire = &wire[..];
            while !wire.is_empty() {
                c.read_tls(&mut wire).unwrap();
                if c.process_new_packets().is_err() {
                    break;
                }
            }
        }
        let seen = s.peer_certificates().and_then(|c| c.first());
        (seen.map(|c| fingerprint(c)), !c.is_handshaking())
    }

    #[test]
    fn whoever_else_answers_doesnt_learn_who_we_are() {
        let new = || {
            let id = Identity::generate().unwrap();
            (TlsConfigs::new(&id).unwrap(), id.fingerprint)
        };
        let ((phone, phone_id), (computer, computer_id), (stranger, _)) = (new(), new(), new());
        let to_it = || phone.client_for(&computer_id);
        assert_eq!(meet(to_it(), &computer), (Some(phone_id.clone()), true));
        assert_eq!(meet(to_it(), &stranger), (None, false));
        // Anyone, to ask for pairing.
        assert_eq!(
            meet(phone.client.clone(), &stranger),
            (Some(phone_id), true)
        );
    }

    #[test]
    fn pairing_code_is_symmetric() {
        let a = "aa".repeat(32);
        let b = "bb".repeat(32);
        let (na, nb) = ([1u8; 32], [2u8; 32]);
        let ch = [7u8; 32];
        let code = pairing_code(&ch, (&a, &na), (&b, &nb));
        assert_eq!(code, pairing_code(&ch, (&b, &nb), (&a, &na)));
        assert_eq!(code.len(), 7);
        assert!(code[..3].bytes().all(|c| c.is_ascii_digit()));
        assert_eq!(&code[3..4], " ");
        // Every input changes it: another device, another number, another connection.
        let c = "cc".repeat(32);
        assert_ne!(code, pairing_code(&ch, (&a, &na), (&c, &nb)));
        assert_ne!(code, pairing_code(&ch, (&a, &na), (&b, &[3u8; 32])));
        assert_ne!(code, pairing_code(&[8u8; 32], (&a, &na), (&b, &nb)));
        // Swapping whose number is whose changes it too.
        assert_ne!(code, pairing_code(&ch, (&a, &nb), (&b, &na)));
    }

    #[test]
    fn commit_hides_and_binds_the_number() {
        let n = pair_nonce().unwrap();
        let c = pair_commit(&n);
        assert_eq!(c.len(), 64);
        assert_eq!(c, pair_commit(&n));
        assert_ne!(c, pair_commit(&pair_nonce().unwrap()));
    }

    #[test]
    fn hex_roundtrip() {
        assert_eq!(hex(&[0, 15, 255]), "000fff");
        assert_eq!(unhex("000fff"), Some(vec![0, 15, 255]));
        assert_eq!(unhex("0g"), None);
        assert_eq!(short_id("a1b2c3d4e5"), "a1b2·c3d4");
    }
}
