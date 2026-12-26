//! Conexiones TCP con `ws2_32.dll`.

use crate::Result;
use alloc::string::ToString;
use core::ptr;

const INVALID: u64 = u64::MAX;
const STREAM: i32 = 1;
const TCP: i32 = 6;
/// Lo máximo que se espera sin recibir nada, en milisegundos.
const TIMEOUT: u32 = 30_000;

#[repr(C)]
struct Information {
    flags: i32,
    family: i32,
    kind: i32,
    protocol: i32,
    length: usize,
    canonical_name: *const u8,
    address: *const u8,
    next: *mut Information,
}

#[link(name = "ws2_32")]
unsafe extern "system" {
    fn WSAStartup(version: u16, data: *mut u64) -> i32;
    fn WSAGetLastError() -> i32;
    fn getaddrinfo(
        name: *const u8,
        service: *const u8,
        hints: *const Information,
        result: *mut *mut Information,
    ) -> i32;
    fn freeaddrinfo(information: *mut Information);
    fn socket(family: i32, kind: i32, protocol: i32) -> u64;
    fn connect(socket: u64, address: *const u8, length: i32) -> i32;
    fn send(socket: u64, data: *const u8, size: i32, flags: i32) -> i32;
    fn recv(socket: u64, data: *mut u8, size: i32, flags: i32) -> i32;
    fn setsockopt(socket: u64, level: i32, name: i32, value: *const u32, length: i32) -> i32;
    fn closesocket(socket: u64) -> i32;
}

pub fn start() -> Result {
    let mut data = [0; 64];
    // SAFETY: `WSADATA` cabe de sobra.
    match unsafe { WSAStartup(0x0202, data.as_mut_ptr()) } {
        0 => Ok(()),
        code => Err(alloc::format!("no se puede usar la red (error {code})").into()),
    }
}

fn explain(code: i32) -> alloc::string::String {
    let reason = match code {
        10051 => "no hay red",
        10054 => "el servidor ha cortado la conexión",
        10060 | 10035 => "el servidor no responde",
        10061 => "el servidor rechaza la conexión",
        11001 | 11004 => "ese servidor no existe",
        11002 => "no responde el servidor de nombres (DNS): ¿hay red?",
        _ => return alloc::format!("error de red {code}"),
    };
    reason.to_string()
}

fn last_error() -> crate::Error {
    // SAFETY: no tiene requisitos.
    explain(unsafe { WSAGetLastError() }).into()
}

pub struct Socket(u64);

impl Socket {
    pub fn connect(host: &str, port: u16) -> Result<Self> {
        let failed = |reason| alloc::format!("no se puede conectar con {host}: {reason}");
        let (name, service) = (alloc::format!("{host}\0"), alloc::format!("{port}\0"));
        let hints = Information {
            flags: 0,
            family: 0,
            kind: STREAM,
            protocol: TCP,
            length: 0,
            canonical_name: ptr::null(),
            address: ptr::null(),
            next: ptr::null_mut(),
        };
        let mut list = ptr::null_mut();
        // SAFETY: los punteros son válidos durante cada llamada, y la lista hasta
        // que se libera.
        unsafe {
            let code = getaddrinfo(name.as_ptr(), service.as_ptr(), &hints, &mut list);
            if code != 0 {
                return Err(failed(explain(code)).into());
            }
            let mut result = Err(failed("no tiene dirección".to_string()).into());
            let mut next = list;
            while let Some(information) = next.as_ref() {
                next = information.next;
                let socket = Self(socket(information.family, STREAM, TCP));
                if socket.0 != INVALID
                    && connect(socket.0, information.address, information.length as i32) == 0
                {
                    socket.limit_waits();
                    result = Ok(socket);
                    break;
                }
                result = Err(failed(explain(WSAGetLastError())).into());
            }
            freeaddrinfo(list);
            result
        }
    }

    fn limit_waits(&self) {
        const SOCKET_LEVEL: i32 = 0xFFFF;
        for option in [0x1005, 0x1006] {
            // SAFETY: el puntero es válido durante la llamada.
            unsafe { setsockopt(self.0, SOCKET_LEVEL, option, &TIMEOUT, 4) };
        }
    }

    pub fn send(&self, mut data: &[u8]) -> Result {
        while !data.is_empty() {
            // SAFETY: el puntero es válido durante la llamada.
            let sent = unsafe { send(self.0, data.as_ptr(), data.len() as i32, 0) };
            if sent <= 0 {
                return Err(last_error());
            }
            data = &data[sent as usize..];
        }
        Ok(())
    }

    /// Devuelve cero cuando el servidor ha terminado.
    pub fn receive(&self, target: &mut [u8]) -> Result<usize> {
        // SAFETY: el puntero es válido durante la llamada.
        let received = unsafe { recv(self.0, target.as_mut_ptr(), target.len() as i32, 0) };
        usize::try_from(received).map_err(|_| last_error())
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        // SAFETY: el socket es nuestro.
        unsafe { closesocket(self.0) };
    }
}
