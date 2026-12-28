//! Channel encrypted with TLS 1.3. The protocol and the checks belong to `rustls`; here data is
//! only moved between it and the socket.

use crate::net::Socket;
use crate::{Result, system};
use alloc::string::ToString;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::time::Duration;
use rustls::client::UnbufferedClientConnection;
use rustls::pki_types::{ServerName, UnixTime};
use rustls::time_provider::TimeProvider;
use rustls::unbuffered::{ConnectionState, EncodeError, EncryptError, UnbufferedStatus};
use rustls::{ClientConfig, RootCertStore};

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
        let now = Duration::from_secs(system::unix_time());
        Some(UnixTime::since_unix_epoch(now))
    }
}

pub fn config() -> Result<Arc<ClientConfig>> {
    if comun::random::hardware().is_none() {
        return Err("esta CPU no genera números aleatorios y no se puede cifrar".into());
    }
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let provider = Arc::new(rustls_rustcrypto::provider());
    let mut config = ClientConfig::builder_with_details(provider, Arc::new(Clock))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = [b"http/1.1".to_vec()].into();
    Ok(Arc::new(config))
}

pub struct Tls {
    socket: Socket,
    connection: UnbufferedClientConnection,
    /// Received and still encrypted.
    incoming: Vec<u8>,
}

/// Repeats a write with more room if it did not fit.
fn encode<E>(
    buffer: &mut Vec<u8>,
    mut action: impl FnMut(&mut [u8]) -> core::result::Result<usize, E>,
    missing: impl Fn(&E) -> Option<usize>,
) -> Result
where
    crate::Error: From<E>,
{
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
                None => return Err(error.into()),
            },
        }
    }
}

impl Tls {
    /// Connects and sends the request.
    pub fn open(config: Arc<ClientConfig>, host: &str, request: &[u8]) -> Result<Self> {
        let name = ServerName::try_from(host.to_string()).map_err(|_| "servidor no válido")?;
        let mut tls = Self {
            socket: Socket::connect(host, 443)?,
            connection: UnbufferedClientConnection::new(config, name)?,
            incoming: Vec::new(),
        };
        let mut request = Some(request);
        while request.is_some() {
            if !tls.advance(&mut request, &mut Vec::new())? {
                return Err("el servidor ha cerrado la conexión al empezar".into());
            }
        }
        Ok(tls)
    }

    /// Appends to `target` whatever arrives. `false` when nothing more is going to arrive.
    pub fn receive(&mut self, target: &mut Vec<u8>) -> Result<bool> {
        let before = target.len();
        while target.len() == before {
            if !self.advance(&mut None, target)? {
                // The last data may arrive together with the closing message.
                return Ok(target.len() > before);
            }
        }
        Ok(true)
    }

    /// Processes whatever there is until it has to wait for the server, and waits once.
    fn advance(&mut self, request: &mut Option<&[u8]>, target: &mut Vec<u8>) -> Result<bool> {
        let mut outgoing = Vec::new();
        let mut used = 0;
        let before = target.len();
        let wait = loop {
            let status = self
                .connection
                .process_tls_records(&mut self.incoming[used..]);
            let UnbufferedStatus {
                mut discard, state, ..
            } = status;
            let mut wait = None;
            match state? {
                ConnectionState::ReadTraffic(mut traffic) => {
                    while let Some(record) = traffic.next_record() {
                        let record = record?;
                        discard += record.discard;
                        target.extend_from_slice(record.payload);
                    }
                }
                ConnectionState::EncodeTlsData(mut data) => {
                    encode(
                        &mut outgoing,
                        |to| data.encode(to),
                        |error| match error {
                            EncodeError::InsufficientSize(size) => Some(size.required_size),
                            EncodeError::AlreadyEncoded => None,
                        },
                    )?;
                }
                ConnectionState::TransmitTlsData(data) => {
                    self.socket.send(&outgoing)?;
                    outgoing.clear();
                    data.done();
                }
                ConnectionState::WriteTraffic(mut traffic) => {
                    if let Some(request) = request.take() {
                        encode(
                            &mut outgoing,
                            |to| traffic.encrypt(request, to),
                            |error| match error {
                                EncryptError::InsufficientSize(size) => Some(size.required_size),
                                EncryptError::EncryptExhausted => None,
                            },
                        )?;
                        self.socket.send(&outgoing)?;
                        return self.discard(used + discard, true);
                    }
                    wait = Some(true);
                }
                ConnectionState::BlockedHandshake => wait = Some(true),
                ConnectionState::PeerClosed | ConnectionState::Closed => wait = Some(false),
                _ => return Err("el servidor no sigue el protocolo TLS".into()),
            }
            used += discard;
            if let Some(wait) = wait {
                break wait;
            }
        };
        self.discard(used, true)?;
        if !wait || target.len() > before {
            return Ok(wait);
        }
        let filled = self.incoming.len();
        self.incoming.resize(filled + 16 * 1024, 0);
        let received = self.socket.receive(&mut self.incoming[filled..])?;
        self.incoming.truncate(filled + received);
        // Without the TLS closing message someone could have truncated the data. The caller knows
        // from the size announced by the response.
        Ok(received > 0)
    }

    fn discard(&mut self, count: usize, result: bool) -> Result<bool> {
        self.incoming.drain(..count);
        Ok(result)
    }
}
