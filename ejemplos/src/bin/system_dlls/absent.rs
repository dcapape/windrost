//! What windrost does not have: it has to say so with the right error, and not end the program.

use crate::{check, hex};
use std::ptr::null;

#[link(name = "dsound", kind = "raw-dylib")]
unsafe extern "system" {
    fn DirectSoundCreate8(device: u64, target: *mut u64, outer: u64) -> i32;
    fn DirectSoundEnumerateW(callback: u64, context: u64) -> i32;
}

#[link(name = "d3d12", kind = "raw-dylib")]
unsafe extern "system" {
    fn D3D12CreateDevice(adapter: u64, level: u32, id: *const [u8; 16], target: *mut u64) -> i32;
}

#[link(name = "mf", kind = "raw-dylib")]
unsafe extern "system" {
    fn MFEnumDeviceSources(attributes: u64, target: *mut u64, count: *mut u32) -> i32;
}

#[link(name = "dxva2", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetNumberOfPhysicalMonitorsFromHMONITOR(monitor: u64, count: *mut u32) -> i32;
    fn DXVA2CreateDirect3DDeviceManager9(token: *mut u32, target: *mut u64) -> i32;
}

#[link(name = "hid", kind = "raw-dylib")]
unsafe extern "system" {
    fn HidD_GetHidGuid(target: *mut [u8; 16]);
    fn HidD_GetAttributes(device: u64, target: *mut [u32; 3]) -> u8;
}

#[link(name = "winusb", kind = "raw-dylib")]
unsafe extern "system" {
    fn WinUsb_Initialize(device: u64, target: *mut u64) -> i32;
}

#[link(name = "dhcpcsvc", kind = "raw-dylib")]
unsafe extern "system" {
    fn DhcpCApiInitialize(version: *mut u32) -> u32;
    fn DhcpCApiCleanup();
}

#[link(name = "dhcpcsvc6", kind = "raw-dylib")]
unsafe extern "system" {
    fn Dhcpv6CApiInitialize(version: *mut u32);
    fn Dhcpv6CApiCleanup();
}

#[link(name = "wldap32", kind = "raw-dylib")]
unsafe extern "C" {
    fn ldap_initW(host: *const u16, port: u32) -> u64;
    fn LdapGetLastError() -> u32;
    fn ldap_err2stringW(error: u32) -> *const u16;
    fn LdapMapErrorToWin32(error: u32) -> u32;
}

pub unsafe fn run() {
    const NO_DRIVER: u32 = 0x8878_0078;
    const UNSUPPORTED: u32 = 0x887A_0004;
    unsafe {
        let mut made = 1;
        let status = DirectSoundCreate8(0, &mut made, 0);
        check("sin tarjeta de sonido", hex(status as u32), hex(NO_DRIVER));
        unsafe extern "system" fn count(_: u64, _: u64, _: u64, seen: *mut u32) -> i32 {
            unsafe { *seen += 1 };
            1
        }
        let mut seen = 0u32;
        let count = count as *const () as u64;
        let status = DirectSoundEnumerateW(count, &raw mut seen as u64);
        check("sonidos enumerados", (status, seen), (0, 0));

        let status = D3D12CreateDevice(0, 0xB000, &[0; 16], &mut made);
        check("sin Direct3D 12", hex(status as u32), hex(UNSUPPORTED));

        let mut cameras = 1;
        let status = MFEnumDeviceSources(0, &mut made, &mut cameras);
        check(
            "sin decir de qué clase",
            (hex(status as u32), cameras),
            (hex(0x8007_0057), 0),
        );
        check(
            "sin control del monitor",
            GetNumberOfPhysicalMonitorsFromHMONITOR(0, &mut cameras),
            0,
        );
        let status = DXVA2CreateDirect3DDeviceManager9(&mut cameras, &mut made);
        check("sin DXVA2", status < 0, true);

        let mut id = [0; 16];
        HidD_GetHidGuid(&mut id);
        check("la clase HID", id[..4] == [0xB2, 0x55, 0x1E, 0x4D], true);
        check("sin mando", HidD_GetAttributes(u64::MAX, &mut [0; 3]), 0);
        check("sin USB", WinUsb_Initialize(u64::MAX, &mut made), 0);

        let mut version = 0;
        check("DHCP", DhcpCApiInitialize(&mut version), 0);
        DhcpCApiCleanup();
        Dhcpv6CApiInitialize(&mut version);
        Dhcpv6CApiCleanup();

        const NOT_SUPPORTED: u32 = 0x5C;
        check("sin LDAP", ldap_initW(null(), 389), 0);
        check("el error de LDAP", LdapGetLastError(), NOT_SUPPORTED);
        let text = crate::read(ldap_err2stringW(NOT_SUPPORTED));
        check("su texto", text.is_empty() || text == "(nulo)", false);
        check("ningún error de LDAP", LdapMapErrorToWin32(0), 0);
    }
}
