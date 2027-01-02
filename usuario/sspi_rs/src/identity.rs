//! Who signs in: what programs give to `AcquireCredentialsHandle`.

use crate::{Protocol, error};
use sspi::{AuthIdentityBuffers, CredentialsBuffers, ErrorKind, Result, Utf16String};
use std::slice;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MultiByteToWideChar(
        page: u32,
        flags: u32,
        text: *const u8,
        size: i32,
        target: *mut u16,
        room: i32,
    ) -> i32;
}

/// `SEC_WINNT_AUTH_IDENTITY`, with its lengths in characters.
#[repr(C)]
struct Plain {
    user: *const u8,
    user_length: u32,
    domain: *const u8,
    domain_length: u32,
    password: *const u8,
    password_length: u32,
    flags: u32,
}

/// `SEC_WINNT_AUTH_IDENTITY_EX`, which is preceded by its version.
#[repr(C)]
struct Extended {
    version: u32,
    size: u32,
    plain: Plain,
    packages: *const u8,
    packages_length: u32,
}

pub struct Credential {
    pub protocol: Protocol,
    /// None to let in whoever has an account in this computer.
    pub identity: Option<CredentialsBuffers>,
    /// Which ones `Negotiate` may choose, as programs write it: `!ntlm`.
    pub packages: String,
}

unsafe fn text(data: *const u8, length: u32, is_wide: bool) -> Vec<u16> {
    if data.is_null() || length == 0 {
        return Vec::new();
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        if is_wide {
            let unit = |at: usize| data.cast::<u16>().add(at).read_unaligned();
            return (0..length as usize).map(unit).collect();
        }
        // In the page of the system, each byte gives at most one.
        let mut wide = vec![0; length as usize];
        let size = length as i32;
        let count = MultiByteToWideChar(0, 0, data, size, wide.as_mut_ptr(), size);
        wide.truncate(count.max(0) as usize);
        wide
    }
}

impl Credential {
    pub unsafe fn new(protocol: Protocol, uses: u32, identity: *const u8) -> Result<Self> {
        const OUTGOING: u32 = 2;
        const VERSION: u32 = 0x200;
        const VERSION_2: u32 = 0x201;
        const WIDE: u32 = 2;
        // To let others in with Kerberos, the computer has to belong to a domain.
        if protocol == Protocol::Kerberos && uses & OUTGOING == 0 {
            return Err(error(ErrorKind::NoCredentials, "no key for this service"));
        }
        if identity.is_null() {
            // To go somewhere else, the program has to say as whom: the password of whoever signs
            // in is not used on its own.
            return match uses & OUTGOING {
                0 => Ok(Self {
                    protocol,
                    identity: None,
                    packages: String::new(),
                }),
                _ => Err(error(ErrorKind::NoCredentials, "no user was given")),
            };
        }
        // SAFETY: the caller guarantees it. The first field of a plain one is an address, which is
        // never that small.
        unsafe {
            let (plain, packages) = match identity.cast::<u32>().read_unaligned() {
                VERSION_2 => {
                    return Err(error(ErrorKind::UnknownCredentials, "packed credentials"));
                }
                VERSION => {
                    let whole = identity.cast::<Extended>().read_unaligned();
                    let packages = (whole.packages, whole.packages_length);
                    (whole.plain, Some(packages))
                }
                _ => (identity.cast::<Plain>().read_unaligned(), None),
            };
            let is_wide = plain.flags & WIDE != 0;
            let read = |data, length| text(data, length, is_wide);
            let packages = packages.map_or_else(Vec::new, |(data, length)| read(data, length));
            let mut user = read(plain.user, plain.user_length);
            let mut domain = read(plain.domain, plain.domain_length);
            // Some write it all in the user.
            let bar = user.iter().position(|&unit| unit == u16::from(b'\\'));
            if let Some(bar) = bar.filter(|_| domain.is_empty()) {
                domain = user[..bar].to_vec();
                user.drain(..=bar);
            }
            let password = read(plain.password, plain.password_length);
            let wrong = |_| error(ErrorKind::UnknownCredentials, "not valid UTF-16");
            let identity = AuthIdentityBuffers::new(
                Utf16String::from_vec(user).map_err(wrong)?,
                Utf16String::from_vec(domain).map_err(wrong)?,
                Utf16String::from_vec(password).map_err(wrong)?,
            );
            Ok(Self {
                protocol,
                identity: Some(CredentialsBuffers::AuthIdentity(identity)),
                packages: String::from_utf16_lossy(&packages),
            })
        }
    }

    /// The signing in with a Microsoft account from another computer is left out: it needs
    /// certificates that windrost does not have.
    pub fn allowed(&self) -> Option<String> {
        const NEVER: &str = "!pku2u";
        Some(match self.packages.is_empty() {
            true => NEVER.into(),
            false => format!("{},{NEVER}", self.packages),
        })
    }
}

/// The name of the computer.
pub fn computer() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "WINDROST".into())
}

/// A text that ends with a null.
pub unsafe fn terminated(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut length = 0;
        while *text.add(length) != 0 {
            length += 1;
        }
        String::from_utf16_lossy(slice::from_raw_parts(text, length))
    }
}
