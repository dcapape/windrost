//! Talking to the Kerberos server, which is the one that knows the passwords of a domain.

use crate::error;
use sspi::network_client::NetworkClient;
use sspi::{ErrorKind, NetworkProtocol, NetworkRequest, Result};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(5);
const PORT: u16 = 88;
/// The most that is accepted from a server: the largest ticket of Windows is of 48,000 bytes.
const LARGEST: usize = 1 << 20;

pub struct Network;

impl NetworkClient for Network {
    fn send(&self, request: &NetworkRequest) -> Result<Vec<u8>> {
        let missing = |_| error(ErrorKind::NoAuthenticatingAuthority, "no Kerberos server");
        let host = request.url.host_str().unwrap_or_default();
        // The brackets of an IPv6 address are only for the URL.
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let port = request.url.port().unwrap_or(PORT);
        let addresses = (host, port).to_socket_addrs().map_err(missing)?;
        let talk = match request.protocol {
            NetworkProtocol::Tcp => with_connection,
            NetworkProtocol::Udp => with_packet,
            _ => {
                let what = "Kerberos through HTTP is not supported";
                return Err(error(ErrorKind::UnsupportedFunction, what));
            }
        };
        let mut last = Err(io::ErrorKind::NotFound.into());
        for address in addresses {
            last = talk(address, &request.data);
            if last.is_ok() {
                break;
            }
        }
        last.map_err(missing)
    }
}

/// Both the question and the answer are preceded by their size.
fn with_connection(address: SocketAddr, data: &[u8]) -> io::Result<Vec<u8>> {
    let mut connection = TcpStream::connect_timeout(&address, PATIENCE)?;
    connection.set_read_timeout(Some(PATIENCE))?;
    connection.set_write_timeout(Some(PATIENCE))?;
    connection.write_all(data)?;
    let mut size = [0; 4];
    connection.read_exact(&mut size)?;
    let length = u32::from_be_bytes(size) as usize;
    if length > LARGEST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut answer = size.to_vec();
    answer.resize(size.len() + length, 0);
    connection.read_exact(&mut answer[size.len()..])?;
    Ok(answer)
}

/// Here the packet itself says its size, but whoever asks expects it in front.
fn with_packet(address: SocketAddr, data: &[u8]) -> io::Result<Vec<u8>> {
    let any: SocketAddr = match address.is_ipv4() {
        true => ([0; 4], 0).into(),
        false => ([0u16; 8], 0).into(),
    };
    let socket = UdpSocket::bind(any)?;
    socket.set_read_timeout(Some(PATIENCE))?;
    socket.connect(address)?;
    socket.send(data)?;
    let mut packet = vec![0; 1 << 16];
    let length = socket.recv(&mut packet)?;
    let mut answer = (length as u32).to_be_bytes().to_vec();
    answer.extend_from_slice(&packet[..length]);
    Ok(answer)
}
