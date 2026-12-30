//! A channel encrypted with TLS on the side of the calling program. The protocol belongs to
//! `rustls`; here it is only given the data the program receives, and the data it has to send is
//! returned.

use crate::trust;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use core::time::Duration;
use rustls::client::UnbufferedClientConnection;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::time_provider::TimeProvider;
use rustls::unbuffered::{ConnectionState, EncodeError, EncryptError, UnbufferedStatus};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error, SignatureScheme,
    SupportedProtocolVersion, version,
};

/// Keys always come from the CPU generator: if it has none, there is no TLS.
#[unsafe(no_mangle)]
unsafe extern "Rust" fn __getrandom_v03_custom(
    target: *mut u8,
    size: usize,
) -> core::result::Result<(), getrandom::Error> {
    // SAFETY: `getrandom` passes a valid block.
    let target = unsafe {
        target.write_bytes(0, size);
        core::slice::from_raw_parts_mut(target, size)
    };
    for chunk in target.chunks_mut(8) {
        let value = comun::random::hardware().ok_or(getrandom::Error::UNSUPPORTED)?;
        chunk.copy_from_slice(&value.to_le_bytes()[..chunk.len()]);
    }
    Ok(())
}

#[derive(Debug)]
struct Clock;

impl TimeProvider for Clock {
    fn current_time(&self) -> Option<UnixTime> {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetSystemTimeAsFileTime(time: *mut u64);
        }
        /// From 1601 to 1970.
        const EPOCH: u64 = 11_644_473_600;
        let mut now = 0;
        // SAFETY: it writes a number.
        unsafe { GetSystemTimeAsFileTime(&mut now) };
        let now = Duration::from_secs((now / 10_000_000).saturating_sub(EPOCH));
        Some(UnixTime::since_unix_epoch(now))
    }
}

/// What a program asks for all its connections.
#[derive(Clone)]
pub struct Options {
    pub tls12: bool,
    pub tls13: bool,
    /// Otherwise, the program checks it.
    pub checks_certificate: bool,
    pub ignored: u32,
    /// What is looked at to know whether they have been revoked.
    pub revocation: u32,
}

/// Checks the certificate, if due, and records what is wrong with it.
#[derive(Debug)]
struct Verifier {
    provider: Arc<CryptoProvider>,
    checks: bool,
    ignored: u32,
    revocation: u32,
    name: String,
    problem: Arc<AtomicU32>,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        server: &CertificateDer<'_>,
        others: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if self.checks {
            let chain: Vec<Vec<u8>> = core::iter::once(server)
                .chain(others)
                .map(|der| der.to_vec())
                .collect();
            let problem = trust::check(&chain, &self.name, self.ignored, self.revocation);
            if problem != 0 {
                self.problem.store(problem, Relaxed);
                return Err(CertificateError::ApplicationVerificationFailure.into());
            }
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls12_signature(message, certificate, signature, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, certificate, signature, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        let algorithms = &self.provider.signature_verification_algorithms;
        algorithms.supported_schemes()
    }
}

/// What the server has chosen.
pub struct Chosen {
    pub is_tls13: bool,
    /// The number of the cipher.
    pub suite: u16,
    pub name: String,
    pub protocol: Option<Vec<u8>>,
}

/// How it is after taking a step.
#[derive(Clone, Copy, PartialEq)]
pub enum State {
    /// Something from the server is missing to finish the handshake.
    Waiting,
    Ready,
    /// The server has said goodbye.
    Closed,
}

pub struct Channel {
    connection: UnbufferedClientConnection,
    incoming: Vec<u8>,
    /// To send to the server.
    pub outgoing: Vec<u8>,
    /// Received and already decrypted.
    pub plain: Vec<u8>,
    problem: Arc<AtomicU32>,
    pub state: State,
}

/// Repeats a write with more room if it did not fit.
fn encode<E>(
    buffer: &mut Vec<u8>,
    mut action: impl FnMut(&mut [u8]) -> Result<usize, E>,
    missing: impl Fn(&E) -> Option<usize>,
) -> Result<(), Error> {
    let start = buffer.len();
    buffer.resize(start + 1024, 0);
    loop {
        match action(&mut buffer[start..]) {
            Ok(size) => {
                buffer.truncate(start + size);
                return Ok(());
            }
            Err(error) => match missing(&error) {
                Some(size) => buffer.resize(start + size, 0),
                None => {
                    buffer.truncate(start);
                    return Err(Error::EncryptError);
                }
            },
        }
    }
}

fn missing(error: &EncryptError) -> Option<usize> {
    match error {
        EncryptError::InsufficientSize(size) => Some(size.required_size),
        EncryptError::EncryptExhausted => None,
    }
}

impl Channel {
    /// `protocols` are the ones offered to talk on top, such as `h2`.
    pub fn new(options: &Options, name: &str, protocols: Vec<Vec<u8>>) -> Result<Self, Error> {
        const IGNORE_NAME: u32 = 0x1000;
        let provider = Arc::new(rustls_rustcrypto::provider());
        let problem = Arc::new(AtomicU32::new(0));
        let verifier = Verifier {
            provider: provider.clone(),
            checks: options.checks_certificate,
            // Without a name there is nothing to compare it with.
            ignored: options.ignored | if name.is_empty() { IGNORE_NAME } else { 0 },
            revocation: options.revocation,
            name: name.into(),
            problem: problem.clone(),
        };
        let mut versions: Vec<&'static SupportedProtocolVersion> = Vec::new();
        if options.tls13 {
            versions.push(&version::TLS13);
        }
        if options.tls12 {
            versions.push(&version::TLS12);
        }
        let mut config = ClientConfig::builder_with_details(provider, Arc::new(Clock))
            .with_protocol_versions(&versions)?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth();
        config.alpn_protocols = protocols;
        // Without a name the server cannot be told which one is being asked for.
        config.enable_sni = !name.is_empty();
        let name = if name.is_empty() { "localhost" } else { name };
        let name = name.strip_suffix('.').unwrap_or(name).to_string();
        let name = ServerName::try_from(name).map_err(|_| CertificateError::NotValidForName)?;
        Ok(Self {
            connection: UnbufferedClientConnection::new(Arc::new(config), name)?,
            incoming: Vec::new(),
            outgoing: Vec::new(),
            plain: Vec::new(),
            problem,
            state: State::Waiting,
        })
    }

    /// What is wrong with the server's certificate, if that is what failed.
    pub fn problem(&self) -> u32 {
        self.problem.load(Relaxed)
    }

    /// Processes what was received until more is needed.
    pub fn advance(&mut self, input: &[u8]) -> Result<State, Error> {
        self.incoming.extend_from_slice(input);
        let mut used = 0;
        let result = loop {
            let status = self
                .connection
                .process_tls_records(&mut self.incoming[used..]);
            let UnbufferedStatus {
                mut discard, state, ..
            } = status;
            let mut done = None;
            match state {
                Err(error) => done = Some(Err(error)),
                Ok(ConnectionState::ReadTraffic(mut traffic)) => {
                    while let Some(record) = traffic.next_record() {
                        match record {
                            Ok(record) => {
                                discard += record.discard;
                                self.plain.extend_from_slice(record.payload);
                            }
                            Err(error) => {
                                done = Some(Err(error));
                                break;
                            }
                        }
                    }
                }
                Ok(ConnectionState::EncodeTlsData(mut data)) => {
                    let written = encode(
                        &mut self.outgoing,
                        |to| data.encode(to),
                        |error| match error {
                            EncodeError::InsufficientSize(size) => Some(size.required_size),
                            EncodeError::AlreadyEncoded => None,
                        },
                    );
                    done = written.err().map(Err);
                }
                Ok(ConnectionState::TransmitTlsData(data)) => data.done(),
                Ok(ConnectionState::BlockedHandshake) => done = Some(Ok(State::Waiting)),
                Ok(ConnectionState::WriteTraffic(_)) => done = Some(Ok(State::Ready)),
                Ok(_) => done = Some(Ok(State::Closed)),
            }
            used += discard;
            if let Some(done) = done {
                break done;
            }
        };
        self.incoming.drain(..used.min(self.incoming.len()));
        self.state = result?;
        Ok(self.state)
    }

    /// Encrypts some data after whatever is left to send.
    pub fn encrypt(&mut self, data: &[u8]) -> Result<(), Error> {
        let mut out = core::mem::take(&mut self.outgoing);
        let status = self.connection.process_tls_records(&mut []);
        let result = match status.state {
            Ok(ConnectionState::WriteTraffic(mut traffic)) => {
                encode(&mut out, |to| traffic.encrypt(data, to), missing)
            }
            Ok(_) => Err(Error::HandshakeNotComplete),
            Err(error) => Err(error),
        };
        self.outgoing = out;
        result
    }

    /// Writes the goodbye.
    pub fn close(&mut self) {
        let mut out = core::mem::take(&mut self.outgoing);
        if let Ok(ConnectionState::WriteTraffic(mut traffic)) =
            self.connection.process_tls_records(&mut []).state
        {
            // If it cannot be done, it is closed without it.
            _ = encode(&mut out, |to| traffic.queue_close_notify(to), missing);
        }
        self.outgoing = out;
    }

    /// The certificates the server has shown, its own first.
    pub fn certificates(&self) -> Vec<Vec<u8>> {
        let chain = self.connection.peer_certificates().unwrap_or_default();
        chain.iter().map(|der| der.to_vec()).collect()
    }

    pub fn chosen(&self) -> Option<Chosen> {
        let suite = self.connection.negotiated_cipher_suite()?;
        Some(Chosen {
            is_tls13: suite.tls13().is_some(),
            suite: suite.suite().into(),
            name: alloc::format!("{:?}", suite.suite()).replace("TLS13_", "TLS_"),
            protocol: self.connection.alpn_protocol().map(<[u8]>::to_vec),
        })
    }
}
