//! A conversation, from the first message until both sides know each other, and what they say to
//! each other afterwards.

use crate::buffers::{self, Buffers};
use crate::identity::{Credential, computer, terminated};
use crate::network::Network;
use crate::server::Server;
use crate::{Outcome, Protocol, error};
use sspi::credssp::SspiContext;
use sspi::ntlm::NtlmConfig;
use sspi::{
    AuthIdentity, BufferType, ClientRequestFlags, CredentialsBuffers, DataRepresentation,
    EncryptionFlags, ErrorKind, KdcResolution, Kerberos, KerberosConfig, Negotiate,
    NegotiateConfig, Ntlm, Result, SecurityBuffer, SecurityStatus, ServerRequestFlags, Sspi,
    SspiImpl,
};

/// Who takes care of the messages.
#[expect(
    clippy::large_enum_variant,
    reason = "there is one for each conversation"
)]
enum Inner {
    Whole(SspiContext),
    /// Letting in those of this computer.
    Own(Server),
}

impl Inner {
    /// Only `sspi-rs` has the rest.
    fn whole(&mut self) -> Result<&mut SspiContext> {
        match self {
            Self::Whole(inner) => Ok(inner),
            Self::Own(_) => Err(error(ErrorKind::UnsupportedFunction, "only for clients")),
        }
    }
}

pub struct Context {
    inner: Inner,
    credential: Option<CredentialsBuffers>,
    is_server: bool,
    pub is_complete: bool,
}

/// When the Kerberos server does not accept the user or the password, Windows says that, and
/// `sspi-rs` that the request is not valid. It only tells them apart in the text, whose version is
/// fixed in `Cargo.toml`.
fn as_windows(found: sspi::Error) -> sspi::Error {
    const DENIED: [&str; 2] = [
        "pre-authentication information was invalid",
        "client not found in Kerberos database",
    ];
    match DENIED
        .iter()
        .any(|text| found.description.starts_with(text))
    {
        true => error(ErrorKind::LogonDenied, &found.description),
        false => found,
    }
}

impl Context {
    pub fn new(credential: &Credential, is_server: bool) -> Result<Self> {
        let Some(identity) = &credential.identity else {
            return match is_server {
                true => Ok(Self {
                    inner: Inner::Own(Server::new(credential.protocol)),
                    credential: None,
                    is_server,
                    is_complete: false,
                }),
                false => Err(error(ErrorKind::NoCredentials, "only to let in")),
            };
        };
        let ntlm = NtlmConfig::new(computer());
        let inner = match credential.protocol {
            Protocol::Ntlm => SspiContext::Ntlm(Ntlm::with_config(ntlm)),
            Protocol::Kerberos if is_server => {
                return Err(error(ErrorKind::NoCredentials, "no key for this service"));
            }
            Protocol::Kerberos => {
                let config = KerberosConfig::new(KdcResolution::KdcUrl(None), computer());
                SspiContext::Kerberos(Kerberos::new_client_from_config(config)?)
            }
            Protocol::Negotiate => {
                let allowed = credential.allowed();
                let config = NegotiateConfig::new(Box::new(ntlm), allowed, computer());
                SspiContext::Negotiate(match (identity, is_server) {
                    (CredentialsBuffers::AuthIdentity(identity), true) => {
                        let wrong = |_| error(ErrorKind::UnknownCredentials, "wrong user name");
                        let identity = AuthIdentity::try_from(identity).map_err(wrong)?;
                        Negotiate::new_server(config, vec![identity])?
                    }
                    _ => Negotiate::new_client(config)?,
                })
            }
        };
        Ok(Self {
            inner: Inner::Whole(inner),
            credential: Some(identity.clone()),
            is_server,
            is_complete: false,
        })
    }

    /// Reads a message and writes the next one. Gives the state and what has been achieved.
    pub unsafe fn step(
        &mut self,
        target: *const u16,
        wanted: u32,
        input: *mut Buffers,
        output: *mut Buffers,
    ) -> Result<(u32, u32)> {
        /// The same in both sides.
        const ALLOCATE: u32 = 0x100;
        if let Inner::Own(server) = &mut self.inner {
            // SAFETY: the caller guarantees it.
            self.is_complete = unsafe { server.step(input, output, wanted)? };
            let status = match self.is_complete {
                true => SecurityStatus::Ok,
                false => SecurityStatus::ContinueNeeded,
            };
            return Ok((status as u32, self.achieved(wanted)));
        }
        // SAFETY: the caller guarantees it.
        let (name, mut input) = unsafe { (terminated(target), buffers::received(input)?) };
        let mut answer = vec![SecurityBuffer::new(Vec::new(), BufferType::Token)];
        let result = match self.is_server {
            true => self.accept(wanted, &mut input, &mut answer),
            false => self.initialize(&name, wanted, &mut input, &mut answer),
        };
        let mut status = result?;
        // In Windows whoever lets in does not have to finish anything: it already knows here
        // whether the password is right.
        if self.is_server {
            let finished = match status {
                SecurityStatus::CompleteNeeded => SecurityStatus::Ok,
                SecurityStatus::CompleteAndContinue => SecurityStatus::ContinueNeeded,
                other => other,
            };
            if finished != status {
                let denied = |_| error(ErrorKind::LogonDenied, "wrong user or password");
                self.inner
                    .whole()?
                    .complete_auth_token(&mut answer)
                    .map_err(denied)?;
                status = finished;
            }
        }
        // SAFETY: the caller guarantees it.
        unsafe { buffers::send(output, &answer[0].buffer, wanted & ALLOCATE != 0)? };
        self.is_complete = status == SecurityStatus::Ok;
        Ok((status as u32, self.achieved(wanted)))
    }

    fn initialize(
        &mut self,
        name: &str,
        wanted: u32,
        input: &mut Vec<SecurityBuffer>,
        output: &mut Vec<SecurityBuffer>,
    ) -> Result<SecurityStatus> {
        let inner = self.inner.whole()?;
        let mut builder = inner
            .initialize_security_context()
            .with_credentials_handle(&mut self.credential)
            .with_context_requirements(ClientRequestFlags::from_bits_retain(wanted))
            .with_target_data_representation(DataRepresentation::Native)
            .with_target_name(name)
            .with_input(input)
            .with_output(output);
        let result = inner
            .initialize_security_context_impl(&mut builder)?
            .resolve_with_client(&Network)
            .map_err(as_windows)?;
        Ok(result.status)
    }

    fn accept(
        &mut self,
        wanted: u32,
        input: &mut Vec<SecurityBuffer>,
        output: &mut Vec<SecurityBuffer>,
    ) -> Result<SecurityStatus> {
        let inner = self.inner.whole()?;
        let builder = inner
            .accept_security_context()
            .with_credentials_handle(&mut self.credential)
            .with_context_requirements(ServerRequestFlags::from_bits_retain(wanted))
            .with_target_data_representation(DataRepresentation::Native)
            .with_input(input)
            .with_output(output);
        let result = inner
            .accept_security_context_impl(builder)?
            .resolve_with_client(&Network)?;
        Ok(result.status)
    }

    /// Of what the program asks for, what it is given. Who the other one is, only Kerberos proves.
    fn achieved(&self, wanted: u32) -> u32 {
        const MUTUAL: u32 = 2;
        /// The order of the messages, secrecy, own memory, three steps, connection, signature and
        /// not acting as the other. The last two change places between one side and the other.
        const CLIENT: u32 = 0x3_0B1C;
        const SERVER: u32 = 0xA_0B1C;
        let known = match self.is_server {
            true => SERVER,
            false => CLIENT,
        };
        match self.protocol() {
            Protocol::Kerberos => wanted & (known | MUTUAL),
            _ => wanted & known,
        }
    }

    pub fn protocol(&self) -> Protocol {
        match &self.inner {
            Inner::Whole(SspiContext::Kerberos(_)) => Protocol::Kerberos,
            Inner::Whole(SspiContext::Negotiate(chosen))
                if chosen.negotiated_protocol().is_kerberos() =>
            {
                Protocol::Kerberos
            }
            _ => Protocol::Ntlm,
        }
    }

    fn check_complete(&self) -> Result<()> {
        match self.is_complete {
            true => Ok(()),
            false => Err(error(ErrorKind::OutOfSequence, "not signed in yet")),
        }
    }

    pub unsafe fn seal(&mut self, quality: u32, message: *mut Buffers) -> Outcome {
        const ONLY_SIGN: u32 = 0x8000_0001;
        self.check_complete()?;
        let is_ntlm = self.protocol() == Protocol::Ntlm;
        if let Inner::Own(server) = &mut self.inner {
            // SAFETY: the caller guarantees it.
            unsafe { server.protect(message, quality != ONLY_SIGN)? };
            return Ok(0);
        }
        let inner = self.inner.whole()?;
        let wrong = || error(ErrorKind::OperationNotSupported, "unknown quality");
        let flags = EncryptionFlags::from_bits(quality).ok_or_else(wrong)?;
        let is_untouched = quality == ONLY_SIGN && is_ntlm;
        // SAFETY: the caller guarantees it.
        let status = unsafe {
            buffers::in_place(message, is_untouched, |message| {
                inner.encrypt_message(flags, message)
            })
        };
        status.map(|status| status as u32)
    }

    pub unsafe fn open(&mut self, message: *mut Buffers) -> Outcome {
        self.check_complete()?;
        if let Inner::Own(server) = &mut self.inner {
            // SAFETY: the caller guarantees it.
            unsafe { server.accept(message, true)? };
            return Ok(0);
        }
        let inner = self.inner.whole()?;
        // SAFETY: the caller guarantees it.
        unsafe { buffers::in_place(message, false, |message| inner.decrypt_message(message))? };
        Ok(0)
    }

    /// In NTLM signing is sealing a message without touching its data, and this way it follows the
    /// same count as the sealed ones. The signatures of Kerberos are another thing, and `sspi-rs`
    /// does not have them.
    fn check_signs(&self) -> Result<()> {
        self.check_complete()?;
        match self.protocol() {
            Protocol::Ntlm => Ok(()),
            _ => {
                let what = "Kerberos signatures";
                Err(error(ErrorKind::UnsupportedFunction, what))
            }
        }
    }

    pub unsafe fn sign(&mut self, message: *mut Buffers) -> Outcome {
        self.check_signs()?;
        if let Inner::Own(server) = &mut self.inner {
            // SAFETY: the caller guarantees it.
            unsafe { server.protect(message, false)? };
            return Ok(0);
        }
        let inner = self.inner.whole()?;
        let flags = EncryptionFlags::empty();
        // SAFETY: the caller guarantees it.
        unsafe {
            buffers::in_place(message, true, |message| {
                inner.encrypt_message(flags, message)
            })?;
        }
        Ok(0)
    }

    pub unsafe fn verify(&mut self, message: *mut Buffers) -> Outcome {
        self.check_signs()?;
        if let Inner::Own(server) = &mut self.inner {
            // SAFETY: the caller guarantees it.
            unsafe { server.accept(message, false)? };
            return Ok(0);
        }
        let inner = self.inner.whole()?;
        // SAFETY: the caller guarantees it.
        unsafe { buffers::in_place(message, true, |message| inner.decrypt_message(message))? };
        Ok(0)
    }

    pub fn sizes(&mut self) -> Result<[u32; 4]> {
        /// The longest message, the signature, without blocks, and what goes before what is sealed.
        const OWN: [u32; 4] = [2888, 16, 1, 16];
        if let Inner::Own(_) = self.inner {
            return Ok(OWN);
        }
        let sizes = self.inner.whole()?.query_context_sizes()?;
        Ok([
            sizes.max_token,
            sizes.max_signature,
            sizes.block,
            sizes.security_trailer,
        ])
    }

    pub fn name(&mut self) -> Result<String> {
        self.check_complete()?;
        if let Inner::Own(server) = &mut self.inner {
            return server.name();
        }
        // Whoever signs in is who the program said; the other side finds it out in the messages.
        if let (false, Some(CredentialsBuffers::AuthIdentity(identity))) =
            (self.is_server, &self.credential)
        {
            let wrong = |_| error(ErrorKind::UnknownCredentials, "wrong user name");
            let identity = AuthIdentity::try_from(identity).map_err(wrong)?;
            return Ok(identity.username.inner().into());
        }
        let names = self.inner.whole()?.query_context_names()?;
        Ok(names.username.inner().into())
    }

    /// The credentials of whoever has been let in. With a user that the program said itself there are
    /// none: it need not be one of this computer.
    pub fn token(&mut self) -> Result<u64> {
        match &mut self.inner {
            Inner::Own(server) => server.token(),
            Inner::Whole(_) => Err(error(ErrorKind::NoImpersonation, "not of this computer")),
        }
    }

    pub fn key(&mut self) -> Result<Vec<u8>> {
        use secrecy::ExposeSecret;
        self.check_complete()?;
        if let Inner::Own(server) = &mut self.inner {
            return server.key();
        }
        let keys = self.inner.whole()?.query_context_session_key()?;
        Ok(keys.session_key.expose_secret().to_vec())
    }
}
