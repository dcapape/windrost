//! Signing in with `secur32.dll`: `NTLM` and `Negotiate`, with both sides in this program, and what
//! can be known of `Kerberos` without a domain.

use std::error::Error;
use std::ptr;
use std::slice;
use windows::Win32::Foundation::{SEC_E_MESSAGE_ALTERED, SEC_E_OK, SEC_I_CONTINUE_NEEDED};
use windows::Win32::Security::Authentication::Identity::*;
use windows::Win32::Security::Credentials::SecHandle;
use windows::Win32::System::Rpc::{
    SEC_WINNT_AUTH_IDENTITY_ANSI, SEC_WINNT_AUTH_IDENTITY_UNICODE, SEC_WINNT_AUTH_IDENTITY_W,
};
use windows::core::{HRESULT, HSTRING, PCSTR, PCWSTR};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

const USER: &str = "prueba";
const DOMAIN: &str = "NINGUNO";
const PASSWORD: &str = "Contraseña-1";
const TARGET: &str = "HTTP/servidor.ninguno.test";
const CLIENT_WANTS: ISC_REQ_FLAGS = ISC_REQ_FLAGS(
    ISC_REQ_CONFIDENTIALITY.0 | ISC_REQ_INTEGRITY.0 | ISC_REQ_MUTUAL_AUTH.0 | ISC_REQ_CONNECTION.0,
);
const SERVER_WANTS: ASC_REQ_FLAGS =
    ASC_REQ_FLAGS(ASC_REQ_CONFIDENTIALITY.0 | ASC_REQ_CONNECTION.0 | ASC_REQ_ALLOCATE_MEMORY.0);

fn buffer(kind: u32, data: &mut [u8]) -> SecBuffer {
    SecBuffer {
        cbBuffer: data.len() as u32,
        BufferType: kind,
        pvBuffer: data.as_mut_ptr().cast(),
    }
}

fn describe(list: &mut [SecBuffer]) -> SecBufferDesc {
    SecBufferDesc {
        ulVersion: SECBUFFER_VERSION,
        cBuffers: list.len() as u32,
        pBuffers: list.as_mut_ptr(),
    }
}

/// One of the two sides.
struct Side {
    credential: SecHandle,
    context: Option<SecHandle>,
    is_server: bool,
    attributes: u32,
}

impl Side {
    /// With `is_wide`, through the functions that receive UTF-16, and otherwise through the others.
    unsafe fn new(package: &str, password: &str, is_server: bool, is_wide: bool) -> Result<Self> {
        let uses = match is_server {
            true => SECPKG_CRED_INBOUND,
            false => SECPKG_CRED_OUTBOUND,
        };
        let mut credential = SecHandle::default();
        // SAFETY: the texts outlive the call.
        unsafe {
            if is_wide {
                let wide = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
                let [mut user, mut domain, mut password] = [USER, DOMAIN, password].map(wide);
                let identity = SEC_WINNT_AUTH_IDENTITY_W {
                    User: user.as_mut_ptr(),
                    UserLength: user.len() as u32,
                    Domain: domain.as_mut_ptr(),
                    DomainLength: domain.len() as u32,
                    Password: password.as_mut_ptr(),
                    PasswordLength: password.len() as u32,
                    Flags: SEC_WINNT_AUTH_IDENTITY_UNICODE,
                };
                AcquireCredentialsHandleW(
                    PCWSTR::null(),
                    &HSTRING::from(package),
                    uses,
                    None,
                    Some((&raw const identity).cast()),
                    None,
                    None,
                    &mut credential,
                    None,
                )?;
            } else {
                // Everything in the user, as some programs give it. The page of windrost is UTF-8.
                let mut user = format!("{DOMAIN}\\{USER}").into_bytes();
                let mut password = password.as_bytes().to_vec();
                let identity = SEC_WINNT_AUTH_IDENTITY_W {
                    User: user.as_mut_ptr().cast(),
                    UserLength: user.len() as u32,
                    Domain: ptr::null_mut(),
                    DomainLength: 0,
                    Password: password.as_mut_ptr().cast(),
                    PasswordLength: password.len() as u32,
                    Flags: SEC_WINNT_AUTH_IDENTITY_ANSI,
                };
                let package = format!("{package}\0");
                AcquireCredentialsHandleA(
                    PCSTR::null(),
                    PCSTR(package.as_ptr()),
                    uses,
                    None,
                    Some((&raw const identity).cast()),
                    None,
                    None,
                    &mut credential,
                    None,
                )?;
            }
        }
        Ok(Self {
            credential,
            context: None,
            is_server,
            attributes: 0,
        })
    }

    /// Reads a message of the other side and gives the next one, with the state.
    unsafe fn step(&mut self, message: &[u8]) -> (HRESULT, Vec<u8>) {
        let mut message = message.to_vec();
        let mut input = [buffer(SECBUFFER_TOKEN, &mut message)];
        let input = describe(&mut input);
        let mut room = vec![0; 4096];
        let mut answer = [buffer(SECBUFFER_TOKEN, &mut room)];
        if self.is_server {
            answer[0] = SecBuffer {
                BufferType: SECBUFFER_TOKEN,
                ..Default::default()
            };
        }
        let mut output = describe(&mut answer);
        let old = self.context.as_ref().map(|old| old as *const SecHandle);
        let mut new = self.context.unwrap_or_default();
        // SAFETY: what is pointed to outlives the calls.
        unsafe {
            let status = if self.is_server {
                AcceptSecurityContext(
                    Some(&self.credential),
                    old,
                    Some(&input),
                    SERVER_WANTS,
                    SECURITY_NATIVE_DREP,
                    Some(&mut new),
                    Some(&mut output),
                    &mut self.attributes,
                    None,
                )
            } else {
                InitializeSecurityContextW(
                    Some(&self.credential),
                    old,
                    Some(HSTRING::from(TARGET).as_ptr()),
                    CLIENT_WANTS,
                    0,
                    SECURITY_NATIVE_DREP,
                    old.is_some().then_some(&raw const input),
                    0,
                    Some(&mut new),
                    Some(&mut output),
                    &mut self.attributes,
                    None,
                )
            };
            if status.is_err() {
                return (status, Vec::new());
            }
            self.context = Some(new);
            let token = &answer[0];
            let bytes = match token.pvBuffer.is_null() {
                true => Vec::new(),
                false => {
                    let data = token.pvBuffer.cast::<u8>();
                    slice::from_raw_parts(data, token.cbBuffer as usize).to_vec()
                }
            };
            if self.is_server && !token.pvBuffer.is_null() {
                let _ = FreeContextBuffer(token.pvBuffer);
            }
            (status, bytes)
        }
    }

    fn context(&self) -> &SecHandle {
        self.context.as_ref().expect("ya hay conversación")
    }

    unsafe fn query<T: Default>(&self, attribute: SECPKG_ATTR) -> Result<T> {
        let mut result = T::default();
        // SAFETY: whoever calls gives the type that corresponds to the attribute.
        unsafe {
            QueryContextAttributesW(self.context(), attribute, (&raw mut result).cast())?;
        }
        Ok(result)
    }

    /// Seals a message, or only signs it, and gives its signature.
    unsafe fn close(&self, data: &mut [u8], is_sealed: bool) -> Result<Vec<u8>> {
        // SAFETY: the buffers outlive the calls.
        unsafe {
            let sizes: SecPkgContext_Sizes = self.query(SECPKG_ATTR_SIZES)?;
            let mut signature = vec![0; sizes.cbSecurityTrailer as usize];
            let mut parts = [
                buffer(SECBUFFER_TOKEN, &mut signature),
                buffer(SECBUFFER_DATA, data),
            ];
            let message = describe(&mut parts);
            match is_sealed {
                true => EncryptMessage(self.context(), 0, &message, 0).ok()?,
                false => MakeSignature(self.context(), 0, &message, 0)?,
            }
            let size = parts[0].cbBuffer as usize;
            signature.truncate(size);
            Ok(signature)
        }
    }

    unsafe fn open(&self, signature: &mut [u8], data: &mut [u8], is_sealed: bool) -> HRESULT {
        let mut parts = [
            buffer(SECBUFFER_TOKEN, signature),
            buffer(SECBUFFER_DATA, data),
        ];
        let message = describe(&mut parts);
        // SAFETY: the buffers outlive the calls.
        unsafe {
            let mut quality = 0;
            match is_sealed {
                true => DecryptMessage(self.context(), &message, 0, Some(&mut quality)),
                false => match VerifySignature(self.context(), &message, 0) {
                    Ok(_) => SEC_E_OK,
                    Err(error) => error.code(),
                },
            }
        }
    }
}

impl Drop for Side {
    fn drop(&mut self) {
        // SAFETY: they are not used again.
        unsafe {
            if let Some(context) = &self.context {
                let _ = DeleteSecurityContext(context);
            }
            let _ = FreeCredentialsHandle(&self.credential);
        }
    }
}

/// The messages come and go until both know each other. Gives how many there have been.
unsafe fn meet(client: &mut Side, server: &mut Side) -> std::result::Result<usize, HRESULT> {
    let mut message = Vec::new();
    let mut count = 0;
    let mut states = [SEC_I_CONTINUE_NEEDED; 2];
    while states != [SEC_E_OK; 2] {
        for (side, state) in [&mut *client, &mut *server].into_iter().zip(&mut states) {
            if *state == SEC_E_OK && message.is_empty() {
                continue;
            }
            // SAFETY: the message outlives the call.
            let (new, answer) = unsafe { side.step(&message) };
            if new.is_err() {
                return Err(new);
            }
            (*state, message) = (new, answer);
            count += !message.is_empty() as usize;
        }
        if count > 10 {
            return Err(SEC_E_MESSAGE_ALTERED);
        }
    }
    Ok(count)
}

unsafe fn talk(package: &str, is_wide: bool) -> Result {
    // SAFETY: each query receives its type.
    unsafe {
        let mut client = Side::new(package, PASSWORD, false, is_wide)?;
        let mut server = Side::new(package, PASSWORD, true, true)?;
        let messages = meet(&mut client, &mut server).map_err(|error| format!("{:#x}", error.0))?;
        println!("{package}: sesión abierta con {messages} mensajes");
        let mutual = client.attributes & ISC_REQ_MUTUAL_AUTH.0 != 0;
        println!("  se comprueba también el servidor: {mutual}");
        let info: SecPkgContext_NegotiationInfoW = client.query(SECPKG_ATTR_NEGOTIATION_INFO)?;
        let chosen = PCWSTR((*info.PackageInfo).Name);
        println!(
            "  con {}, estado {}",
            chosen.to_string()?,
            info.NegotiationState
        );
        FreeContextBuffer(info.PackageInfo.cast())?;
        for (side, text) in [(&client, "quiere entrar"), (&server, "ha entrado")] {
            let name: SecPkgContext_NamesW = side.query(SECPKG_ATTR_NAMES)?;
            println!("  {text} {}", PCWSTR(name.sUserName).to_string()?);
            FreeContextBuffer(name.sUserName.cast())?;
        }
        let keys: Vec<Vec<u8>> = [&client, &server]
            .into_iter()
            .map(|side| {
                let key: SecPkgContext_SessionKey = side.query(SECPKG_ATTR_SESSION_KEY)?;
                let size = key.SessionKeyLength as usize;
                let copy = slice::from_raw_parts(key.SessionKey, size).to_vec();
                FreeContextBuffer(key.SessionKey.cast())?;
                Ok(copy)
            })
            .collect::<Result<_>>()?;
        println!(
            "  la misma clave de {}: {}",
            keys[0].len(),
            keys[0] == keys[1]
        );
        for (from, to) in [(&client, &server), (&server, &client), (&client, &server)] {
            for is_sealed in [true, false] {
                let text = "Un mensaje".as_bytes();
                let mut data = text.to_vec();
                let mut signature = from.close(&mut data, is_sealed)?;
                let is_hidden = data != text;
                let status = to.open(&mut signature, &mut data, is_sealed);
                if status.is_err() || is_hidden != is_sealed || data != text {
                    println!("  MAL: {status:?}, tapado {is_hidden}, {data:?}");
                }
            }
        }
        let mut data = b"Un mensaje".to_vec();
        let mut signature = client.close(&mut data, false)?;
        data[0] ^= 1;
        let status = server.open(&mut signature, &mut data, false);
        println!("  un mensaje cambiado: {:#x}", status.0);
        Ok(())
    }
}

unsafe fn packages() -> Result {
    let (mut count, mut list) = (0, ptr::null_mut());
    // SAFETY: the list is freed once.
    unsafe {
        EnumerateSecurityPackagesW(&mut count, &mut list)?;
        for package in slice::from_raw_parts(list, count as usize) {
            println!("hay {}", PCWSTR(package.Name).to_string()?);
        }
        FreeContextBuffer(list.cast())?;
    }
    Ok(())
}

fn main() -> Result {
    // SAFETY: each function says what it needs.
    unsafe {
        packages()?;
        talk("NTLM", true)?;
        talk("ntlm", false)?;
        talk("Negotiate", true)?;
        for package in ["NTLM", "Negotiate"] {
            let mut client = Side::new(package, "Otra-2", false, true)?;
            let mut server = Side::new(package, PASSWORD, true, true)?;
            let error = meet(&mut client, &mut server).err().unwrap_or_default();
            println!("{package}, otra contraseña: {:#x}", error.0);
        }
        // Without a domain there is nobody to ask for the ticket.
        let mut client = Side::new("Kerberos", PASSWORD, false, true)?;
        println!("Kerberos sin dominio: {:#x}", client.step(&[]).0.0);
        let mut credential = SecHandle::default();
        let status = AcquireCredentialsHandleW(
            PCWSTR::null(),
            &HSTRING::from("Negotiate"),
            SECPKG_CRED_OUTBOUND,
            None,
            None,
            None,
            None,
            &mut credential,
            None,
        );
        let error = status.err().map_or(0, |error| error.code().0);
        println!("sin decir el usuario: {error:#x}");
    }
    println!("inicio de sesión terminado");
    Ok(())
}
