//! From names to addresses and back.

use std::ffi::{c_char, c_void};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::ptr;
use std::sync::Once;

pub const V4: u16 = 2;
pub const V6: u16 = 23;

#[link(name = "ws2_32")]
unsafe extern "system" {
    fn WSAStartup(version: u16, data: *mut c_void) -> i32;
    fn getnameinfo(
        address: *const c_void,
        length: i32,
        host: *mut c_char,
        host_size: u32,
        service: *mut c_char,
        service_size: u32,
        flags: i32,
    ) -> i32;
}

/// `sockaddr_in6`, or `sockaddr_in` with only the first 16 bytes.
pub fn socket_address(address: IpAddr, scope: u32) -> ([u8; 28], usize) {
    let mut data = [0; 28];
    match address {
        IpAddr::V4(address) => {
            data[..2].copy_from_slice(&V4.to_le_bytes());
            data[4..8].copy_from_slice(&address.octets());
            (data, 16)
        }
        IpAddr::V6(address) => {
            data[..2].copy_from_slice(&V6.to_le_bytes());
            data[8..24].copy_from_slice(&address.octets());
            data[24..].copy_from_slice(&scope.to_le_bytes());
            (data, 28)
        }
    }
}

/// The address of a host, of one version or of any, and its interface, for those that only work on
/// their network.
pub fn resolve(host: &str, version: Option<u16>) -> Option<(IpAddr, u32)> {
    let mut all = (host, 0).to_socket_addrs().ok()?;
    let fits = |address: &SocketAddr| match version {
        Some(version) => address.is_ipv4() == (version == V4),
        None => true,
    };
    let scope = |address: SocketAddr| match address {
        SocketAddr::V4(_) => 0,
        SocketAddr::V6(address) => address.scope_id(),
    };
    all.find(fits).map(|address| (address.ip(), scope(address)))
}

/// The name of an address, if it has one.
pub fn reverse(address: IpAddr) -> Option<String> {
    const NAME_REQUIRED: i32 = 4;
    static START: Once = Once::new();
    START.call_once(|| {
        let mut data = [0_u64; 64];
        // SAFETY: it needs 408 bytes.
        unsafe { WSAStartup(0x202, data.as_mut_ptr().cast()) };
    });
    let (address, length) = socket_address(address, 0);
    let mut name = [0; 1025];
    // SAFETY: the pointers are valid during the call, and the sizes are theirs.
    let error = unsafe {
        getnameinfo(
            address.as_ptr().cast(),
            length as i32,
            name.as_mut_ptr().cast(),
            name.len() as u32,
            ptr::null_mut(),
            0,
            NAME_REQUIRED,
        )
    };
    let end = name.iter().position(|&byte: &u8| byte == 0)?;
    (error == 0 && end > 0).then(|| String::from_utf8_lossy(&name[..end]).into_owned())
}
