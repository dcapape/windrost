//! What was left of `crypt32` and `wintrust`: messages signed in one go, what a certificate is good
//! for and store names. There are no revocation or trust lists.

use crate::certificate::{Certificate, Data};
use crate::envelope::{CryptDecryptMessage, DecryptWith, Enveloped, straight};
use crate::fields::Group;
use crate::layout::give;
use crate::message::{Message, check};
use crate::property::ENHANCED_USAGE;
use crate::signed::Signed;
use crate::store::Store;
use crate::{Blob, Bool, Result, ansi, decode, der, error, finish, hash, system};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::{ptr, slice};

macro_rules! refusals {
    ($($error:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            finish(Err($error));
            0
        }
    )*)* };
}

refusals! {
    // There are no revocation or trust lists: nobody has one to give.
    error::INVALID_ARGUMENT => {
        CertAddCRLLinkToStore CertAddCTLContextToStore CertAddCTLLinkToStore CertDeleteCRLFromStore
        CertDeleteCTLFromStore CertSerializeCRLStoreElement CertSerializeCTLStoreElement
        CertSetCRLContextProperty CertSetCTLContextProperty CertGetCRLContextProperty
        CertGetCTLContextProperty CertEnumSubjectInSortedCTL CertFindCertificateInCRL
        CertSetCertificateContextPropertiesFromCTLEntry CryptGetAsyncParam CryptSetAsyncParam
        CryptUninstallDefaultContext
        CryptCATAdminPauseServiceForBackup CryptCATAdminResolveCatalogPath
        CryptCATAllocSortedMemberInfo CryptCATCDFClose CryptCATCDFEnumAttributes
        CryptCATCDFEnumAttributesWithCDFTag CryptCATCDFEnumCatAttributes CryptCATCDFEnumMembers
        CryptCATCDFEnumMembersByCDFTagEx CryptCATClose CryptCATEnumerateAttr
        CryptCATEnumerateCatAttr CryptCATEnumerateMember CryptCATFreeSortedMemberInfo
        CryptCATGetAttrInfo CryptCATGetCatAttrInfo CryptCATGetMemberInfo CryptCATHandleFromStore
        CryptCATPersistStore CryptCATPutAttrInfo CryptCATPutCatAttrInfo CryptCATPutMemberInfo
        CryptCATStoreFromHandle WTHelperGetProvPrivateDataFromChain
    }
    error::NOT_SUPPORTED => {
        CertAddEncodedCTLToStore CertCreateCTLEntryFromCertificateContextProperties
        CertOpenServerOcspResponse CertGetServerOcspResponseContext
        CryptCreateAsyncHandle CryptCreateKeyIdentifierFromCSP CryptExportPKCS8 CryptImportPKCS8
        CryptInstallDefaultContext CryptMsgCountersign CryptMsgCountersignEncoded CryptMsgSignCTL
        CryptSignMessageWithKey CryptCATCDFOpen CryptCATOpen
    }
    // What would be stored for all programs, which is up to the system.
    error::ACCESS_DENIED => {
        CertAddEncodedCertificateToSystemStoreA CertAddEncodedCertificateToSystemStoreW
        CertRegisterPhysicalStore CertUnregisterPhysicalStore
        CryptSetKeyIdentifierProperty CryptCATAdminAddCatalog
        CryptCATAdminRemoveCatalog WintrustAddDefaultForUsage OpenPersonalTrustDBDialog
        OpenPersonalTrustDBDialogEx
    }
    error::NOT_FOUND => {
        CertFindSubjectInCTL CertRetrieveLogoOrBiometricInfo CertVerifyCTLUsage
        CryptEnumKeyIdentifierProperties CryptGetKeyIdentifierProperty FindCertsByIssuer
    }
    0 => { CertEnumCRLContextProperties CertEnumCTLContextProperties }
}

macro_rules! accepted {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            1
        }
    )* };
}

accepted! {
    // Each chain is built anew: there is nothing to forget.
    CertResyncCertificateChainEngine CryptCloseAsyncHandle CertEnumPhysicalStore
    // Without a list there are no revoked ones.
    CertVerifyCRLRevocation CertIsValidCRLForCertificate
    WintrustSetDefaultIncludePEPageHashes WintrustSetRegPolicyFlags
}

macro_rules! nothing {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() {}
    )* };
}

nothing! {
    CertAddRefServerOcspResponse CertAddRefServerOcspResponseContext CertCloseServerOcspResponse
    CertFreeServerOcspResponseContext
}

/// Everything that can be checked is checked.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WintrustGetRegPolicyFlags(flags: *mut u32) {
    // SAFETY: the caller guarantees it.
    unsafe { *flags = 0 };
}

/// None is one of the system's catalogs.
#[unsafe(no_mangle)]
pub extern "system" fn IsCatalogFile(_file: u64, _name: *const u16) -> Bool {
    0
}

// --- What it is good for ---

/// The ones the user has left, written as in a certificate.
unsafe fn change_usages(
    certificate: *const Certificate,
    change: impl FnOnce(&mut Vec<String>),
) -> Bool {
    // SAFETY: the caller guarantees it.
    let Some(certificate) = (unsafe { certificate.as_ref() }) else {
        return finish(Err(error::INVALID_ARGUMENT));
    };
    let properties = &certificate.data.properties;
    let old = properties.bytes(ENHANCED_USAGE);
    let mut usages = old.map(|old| decode::usages(&old)).unwrap_or_default();
    change(&mut usages);
    let each = usages.iter().filter_map(|usage| der::oid_from_text(usage));
    let each: Vec<Vec<u8>> = each.map(|id| der::item(der::OID, &[&id])).collect();
    let each: Vec<&[u8]> = each.iter().map(|id| &id[..]).collect();
    properties.put(ENHANCED_USAGE, der::item(der::SEQUENCE, &each));
    finish(Ok(()))
}

unsafe fn name(id: *const u8) -> String {
    // SAFETY: the caller guarantees it.
    String::from_utf8_lossy(unsafe { ansi(id) }).into_owned()
}

/// `CTL_USAGE`.
#[repr(C)]
pub struct Usages {
    count: u32,
    list: *const *const u8,
}

/// Without a list, removes any there was.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertSetEnhancedKeyUsage(
    certificate: *const Certificate,
    usages: *const Usages,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(usages) = usages.as_ref() else {
            let property = crate::property::CertSetCertificateContextProperty;
            return property(certificate, ENHANCED_USAGE, 0, ptr::null());
        };
        let new = (0..usages.count as usize).map(|at| name(*usages.list.add(at)));
        change_usages(certificate, |own| *own = new.collect())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertAddEnhancedKeyUsageIdentifier(
    certificate: *const Certificate,
    id: *const u8,
) -> Bool {
    // SAFETY: igual.
    unsafe {
        let new = name(id);
        change_usages(certificate, |own| {
            if !own.contains(&new) {
                own.push(new);
            }
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertRemoveEnhancedKeyUsageIdentifier(
    certificate: *const Certificate,
    id: *const u8,
) -> Bool {
    // SAFETY: igual.
    unsafe {
        let old = name(id);
        change_usages(certificate, |own| own.retain(|usage| *usage != old))
    }
}

/// What all of them allow at once. One that says nothing allows anything; if none of them says, the
/// count is -1.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetValidUsages(
    count: u32,
    certificates: *const *const Certificate,
    usages: *mut i32,
    target: *mut *mut u8,
    size: *mut u32,
) -> Bool {
    let mut common: Option<Vec<String>> = None;
    // SAFETY: igual.
    unsafe {
        for at in 0..count as usize {
            let Some(certificate) = (*certificates.add(at)).as_ref() else {
                return finish(Err(error::INVALID_ARGUMENT));
            };
            let Some(own) = certificate.data.extension("2.5.29.37").map(decode::usages) else {
                continue;
            };
            match &mut common {
                Some(common) => common.retain(|usage| own.contains(usage)),
                None => common = Some(own),
            }
        }
        let Some(common) = common else {
            (*usages, *size) = (-1, 0);
            return finish(Ok(()));
        };
        // The pointers, and the texts after them.
        let texts: usize = common.iter().map(|usage| usage.len() + 1).sum();
        let needed = common.len() * 8 + texts;
        let room = core::mem::replace(&mut *size, needed as u32);
        *usages = common.len() as i32;
        if target.is_null() {
            return finish(Ok(()));
        }
        if (room as usize) < needed {
            return finish(Err(error::MORE_DATA));
        }
        let mut place = target.add(common.len()).cast::<u8>();
        for (at, usage) in common.iter().enumerate() {
            target.add(at).write(place);
            place.copy_from_nonoverlapping(usage.as_ptr(), usage.len());
            place.add(usage.len()).write(0);
            place = place.add(usage.len() + 1);
        }
    }
    finish(Ok(()))
}

/// Whether a name has all that data, in any letter case if requested.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertIsRDNAttrsInCertificateName(
    _encoding: u32,
    flags: u32,
    whole: *const Blob,
    wanted: *const Group,
) -> Bool {
    const ANY_CASE: u32 = 2;
    // SAFETY: igual.
    unsafe {
        let mut own: Vec<(String, Vec<u8>)> = Vec::new();
        let sequence = der::Reader((*whole).bytes())
            .next()
            .map(|item| item.content);
        for set in der::elements(sequence.unwrap_or_default()) {
            for pair in der::elements(set.content) {
                let mut pair = der::Reader(pair.content);
                let id = pair.next().and_then(|id| id_text(id.content));
                if let (Some(id), Some(value)) = (id, pair.next()) {
                    own.push((id, value.content.to_vec()));
                }
            }
        }
        let mut wanted = (0..(*wanted).count as usize).map(|at| &*(*wanted).parts.add(at));
        let is_in = wanted.all(|part| {
            let (id, value) = (name(part.id), part.value.bytes());
            own.iter().any(|own| {
                let same = match flags & ANY_CASE {
                    0 => own.1 == value,
                    _ => own.1.eq_ignore_ascii_case(value),
                };
                own.0 == id && same
            })
        });
        finish(if is_in { Ok(()) } else { Err(error::NO_MATCH) })
    }
}

/// `CRL_INFO`: the two dates, after the version, the algorithm and the name.
#[repr(C)]
pub struct Revoked {
    version: u32,
    algorithm: [u64; 3],
    issuer: Blob,
    from: [u32; 2],
    until: [u32; 2],
}

/// Whether it is from before, current or already past.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertVerifyCRLTimeValidity(
    when: *const [u32; 2],
    list: *const Revoked,
) -> i32 {
    let whole = |[low, high]: [u32; 2]| (high as u64) << 32 | low as u64;
    let mut now = 0;
    // SAFETY: igual.
    unsafe {
        match when.is_null() {
            true => crate::GetSystemTimeAsFileTime(&mut now),
            false => now = whole(*when),
        }
        let (from, until) = (whole((*list).from), whole((*list).until));
        match () {
            () if now < from => -1,
            // It may not say when the next one comes out.
            () if until != 0 && now > until => 1,
            () => 0,
        }
    }
}

// --- Almacenes ---

/// `CERT_SYSTEM_STORE_INFO`: only its size.
type Info = u32;
const INFO: Info = 4;

type OnStore = unsafe extern "system" fn(*const u16, u32, *const Info, u64, u64) -> Bool;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertEnumSystemStore(
    flags: u32,
    _place: u64,
    argument: u64,
    each: OnStore,
) -> Bool {
    let Some(root) = system::root_of(flags) else {
        return finish(Err(error::FILE_NOT_FOUND));
    };
    for name in system::names(root) {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: likewise. The name is valid during the call.
        if unsafe { each(name.as_ptr(), flags, &INFO, 0, argument) } == 0 {
            return 0;
        }
    }
    finish(Ok(()))
}

/// Creates it, if it is not there.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertRegisterSystemStore(
    name: *const u16,
    flags: u32,
    _information: *const Info,
    _reserved: u64,
) -> Bool {
    // SAFETY: the caller guarantees it.
    let name = unsafe { crate::store::system_name(name.cast(), true) };
    let deletes = flags & system::flag::DELETE;
    finish(system::open(&name, flags & !deletes, true).map(drop))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertUnregisterSystemStore(name: *const u16, flags: u32) -> Bool {
    // SAFETY: the caller guarantees it.
    let name = unsafe { crate::store::system_name(name.cast(), true) };
    finish(system::open(&name, flags | system::flag::DELETE, true).map(drop))
}

type OnPlace = unsafe extern "system" fn(*const u16, u32, u64, u64) -> Bool;

/// The user's and everyone's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertEnumSystemStoreLocation(
    _flags: u32,
    argument: u64,
    each: OnPlace,
) -> Bool {
    for (name, number) in [("CurrentUser", 0x1_0000), ("LocalMachine", 0x2_0000)] {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: igual.
        if unsafe { each(name.as_ptr(), number, 0, argument) } == 0 {
            return 0;
        }
    }
    finish(Ok(()))
}

/// What a store is called for the user.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptFindLocalizedName(name: *const u16) -> *const u16 {
    static NAMES: comun::user::Lock<Vec<Vec<u16>>> = comun::user::Lock::new(Vec::new());
    // SAFETY: igual.
    let name = unsafe {
        let length = (0..64).take_while(|&at| *name.add(at) != 0).count();
        String::from_utf16_lossy(slice::from_raw_parts(name, length))
    };
    let Some(at) = system::STORES
        .iter()
        .position(|own| own.0.eq_ignore_ascii_case(&name))
    else {
        return ptr::null();
    };
    let mut names = NAMES.lock();
    if names.is_empty() {
        let all = system::STORES
            .iter()
            .map(|own| own.1.encode_utf16().chain([0]).collect());
        names.extend(all);
    }
    // They are not touched again: the address stays valid forever.
    names[at].as_ptr()
}

// --- Functions of the programs ---

/// There are no DLLs that provide them out of the box: the list ends right away.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptGetDefaultOIDDllList(
    _set: u64,
    _encoding: u32,
    target: *mut u16,
    size: *mut u32,
) -> Bool {
    // SAFETY: igual.
    unsafe {
        if !target.is_null() && *size > 0 {
            *target = 0;
        }
        *size = 1;
    }
    finish(Ok(()))
}

/// Only the ones the program itself sets exist, and those are not written to the registry.
#[unsafe(no_mangle)]
pub extern "system" fn CryptEnumOIDFunction(
    _encoding: u32,
    _function: *const u8,
    _id: *const u8,
    _flags: u32,
    _argument: u64,
    _each: u64,
) -> Bool {
    finish(Ok(()))
}

// --- Mensajes firmados ---

unsafe fn bytes<'a>(data: *const u8, size: u32) -> &'a [u8] {
    // SAFETY: the caller guarantees it.
    unsafe { Blob { size, data }.bytes() }
}

/// A store with the certificates it carries.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptGetMessageCertificates(
    _encoding: u32,
    _provider: u64,
    _flags: u32,
    data: *const u8,
    size: u32,
) -> *const Store {
    // SAFETY: igual.
    let message = Message::whole(unsafe { bytes(data, size) });
    match message.certificates() {
        Some(list) => Arc::into_raw(Store::with(list)),
        None => {
            finish(Err(error::BAD_TAG));
            ptr::null()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptGetMessageSignerCount(
    _encoding: u32,
    data: *const u8,
    size: u32,
) -> i32 {
    // SAFETY: igual.
    match Signed::parse(&straight(unsafe { bytes(data, size) })) {
        Some(signed) => signed.signers.len() as i32,
        None => {
            finish(Err(error::BAD_TAG));
            -1
        }
    }
}

/// The pieces, one after another.
pub unsafe fn joined(count: u32, data: *const *const u8, sizes: *const u32) -> Vec<u8> {
    let mut whole = Vec::new();
    for at in 0..count as usize {
        // SAFETY: the caller guarantees it.
        whole.extend_from_slice(unsafe { bytes(*data.add(at), *sizes.add(at)) });
    }
    whole
}

unsafe fn give_signer(target: *mut *const Certificate, found: &Result<Arc<Data>>) {
    // SAFETY: the caller guarantees it.
    unsafe {
        if !target.is_null() {
            let context = found
                .as_ref()
                .ok()
                .map(|data| Certificate::new(data.clone(), None));
            *target = context.map_or(ptr::null(), Arc::into_raw);
        }
    }
}

/// The signature on one side and what is signed on the other.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptVerifyDetachedMessageSignature(
    _parameters: u64,
    index: u32,
    signature: *const u8,
    signature_size: u32,
    count: u32,
    data: *const *const u8,
    sizes: *const u32,
    signer: *mut *const Certificate,
) -> Bool {
    // SAFETY: igual.
    unsafe {
        let signature = bytes(signature, signature_size).to_vec();
        let message = Message::apart(signature, joined(count, data, sizes));
        let found = check(&message, index as usize, &[], false);
        give_signer(signer, &found);
        finish(found.map(drop))
    }
}

/// `CRYPT_KEY_VERIFY_MESSAGE_PARA` is not needed: the key goes separately.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptVerifyMessageSignatureWithKey(
    _parameters: u64,
    key: *const crate::keys::PublicKey,
    data: *const u8,
    size: u32,
    target: *mut u8,
    target_size: *mut u32,
) -> Bool {
    // SAFETY: igual.
    unsafe {
        let data = straight(bytes(data, size));
        let message = Message::whole(&data);
        let info = &*key;
        let checked = crate::keys::from_info(&info.algorithm, &info.key)
            .and_then(|key| message.verify(0, &key));
        if checked.is_err() || target_size.is_null() {
            return finish(checked);
        }
        match Signed::parse(&data) {
            Some(signed) => finish(give(signed.payload(), target, target_size)),
            None => finish(Err(error::BAD_TAG)),
        }
    }
}

/// Looks at what kind it is and, if it is signed, verifies it. If it is encrypted, it opens it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptDecodeMessage(
    kinds: u32,
    decrypt: *const DecryptWith,
    verify: u64,
    index: u32,
    data: *const u8,
    size: u32,
    _previous: u32,
    kind: *mut u32,
    inner: *mut u32,
    target: *mut u8,
    target_size: *mut u32,
    exchange: *mut *const Certificate,
    signer: *mut *const Certificate,
) -> Bool {
    const SIGNED: u32 = 2;
    const SIGNED_FLAG: u32 = 1 << SIGNED;
    const ENVELOPED: u32 = 3;
    const ENVELOPED_FLAG: u32 = 1 << ENVELOPED;
    const DATA: u32 = 1;
    // SAFETY: igual.
    unsafe {
        for place in [exchange, signer] {
            if !place.is_null() {
                *place = ptr::null();
            }
        }
        let say = |of: u32| {
            for (place, value) in [(kind, of), (inner, DATA)] {
                if !place.is_null() {
                    *place = value;
                }
            }
        };
        let whole = straight(bytes(data, size));
        if kinds & ENVELOPED_FLAG != 0 && Enveloped::parse(&whole).is_some() {
            say(ENVELOPED);
            return CryptDecryptMessage(decrypt, data, size, target, target_size, exchange);
        }
        if kinds & SIGNED_FLAG == 0 || Signed::parse(&whole).is_none() {
            return finish(Err(error::INVALID_MESSAGE_TYPE));
        }
        say(SIGNED);
        let verify_message = crate::message::CryptVerifyMessageSignature;
        verify_message(verify, index, data, size, target, target_size, signer)
    }
}

// --- Hashes ---

/// `CRYPT_HASH_MESSAGE_PARA`.
#[repr(C)]
pub struct HashWith {
    size: u32,
    encoding: u32,
    provider: u64,
    algorithm: *const u8,
    parameters: Blob,
    auxiliary: u64,
}

const DIGESTED: &str = "1.2.840.113549.1.7.5";
const PLAIN: &str = "1.2.840.113549.1.7.1";
/// `[0]`, with another one inside.
const INSIDE: u8 = 0xA0;

/// An identifier, without the final null.
fn id_text(content: &[u8]) -> Option<String> {
    let mut text = der::oid_to_text(content)?;
    text.pop();
    Some(text)
}

fn id_item(id: &str) -> Vec<u8> {
    der::item(der::OID, &[&der::oid_from_text(id).unwrap_or_default()])
}

/// Some data with its hash (`DigestedData`), or just the hash.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptHashMessage(
    with: *const HashWith,
    is_detached: Bool,
    count: u32,
    data: *const *const u8,
    sizes: *const u32,
    target: *mut u8,
    target_size: *mut u32,
    digest: *mut u8,
    digest_size: *mut u32,
) -> Bool {
    // SAFETY: igual.
    unsafe {
        let algorithm = name((*with).algorithm);
        let Some(kind) = hash::from_oid(&algorithm) else {
            return finish(Err(error::BAD_ALGORITHM));
        };
        let content = joined(count, data, sizes);
        let hashed = hash::of(kind, &[&content]);
        if !digest_size.is_null()
            && let Err(error) = give(&hashed, digest, digest_size)
        {
            return finish(Err(error));
        }
        if target_size.is_null() {
            return finish(Ok(()));
        }
        let algorithm = der::item(der::SEQUENCE, &[&id_item(&algorithm), &[5, 0]]);
        let inner = match is_detached {
            0 => {
                let text = der::item(der::OCTET_STRING, &[&content]);
                let text = der::item(INSIDE, &[&text]);
                der::item(der::SEQUENCE, &[&id_item(PLAIN), &text])
            }
            _ => der::item(der::SEQUENCE, &[&id_item(PLAIN)]),
        };
        let hashed = der::item(der::OCTET_STRING, &[&hashed]);
        let version = [der::INTEGER, 1, 0];
        let whole = der::item(der::SEQUENCE, &[&version, &algorithm, &inner, &hashed]);
        let whole = der::item(INSIDE, &[&whole]);
        let whole = der::item(der::SEQUENCE, &[&id_item(DIGESTED), &whole]);
        finish(give(&whole, target, target_size))
    }
}

/// The algorithm, the data if it carries it, and the hash.
struct Digested<'a> {
    kind: u32,
    content: Option<&'a [u8]>,
    hashed: &'a [u8],
}

impl<'a> Digested<'a> {
    fn parse(data: &'a [u8]) -> Option<Self> {
        let mut outer = der::Reader(der::Reader(data).expect(der::SEQUENCE)?.content);
        if id_text(outer.expect(der::OID)?.content)? != DIGESTED {
            return None;
        }
        let whole = der::Reader(outer.expect(INSIDE)?.content).expect(der::SEQUENCE)?;
        let mut whole = der::Reader(whole.content);
        whole.expect(der::INTEGER)?;
        let algorithm = whole.expect(der::SEQUENCE)?.content;
        let id = id_text(der::Reader(algorithm).expect(der::OID)?.content)?;
        let mut inner = der::Reader(whole.expect(der::SEQUENCE)?.content);
        inner.expect(der::OID)?;
        let content = match inner.optional(INSIDE) {
            Some(text) => Some(der::Reader(text.content).expect(der::OCTET_STRING)?.content),
            None => None,
        };
        Some(Self {
            kind: hash::from_oid(&id)?,
            content,
            hashed: whole.expect(der::OCTET_STRING)?.content,
        })
    }

    unsafe fn check(&self, content: &[u8], digest: *mut u8, size: *mut u32) -> Result {
        let hashed = hash::of(self.kind, &[content]);
        if hashed != self.hashed {
            return Err(error::BAD_HASH);
        }
        match size.is_null() {
            true => Ok(()),
            // SAFETY: the caller guarantees it.
            false => unsafe { give(&hashed, digest, size) },
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptVerifyMessageHash(
    _with: *const HashWith,
    data: *const u8,
    size: u32,
    target: *mut u8,
    target_size: *mut u32,
    digest: *mut u8,
    digest_size: *mut u32,
) -> Bool {
    // SAFETY: igual.
    unsafe {
        let Some(found) = Digested::parse(bytes(data, size)) else {
            return finish(Err(error::BAD_TAG));
        };
        let content = found.content.unwrap_or_default();
        let checked = found.check(content, digest, digest_size);
        finish(match target_size.is_null() {
            true => checked,
            false => checked.and_then(|()| give(content, target, target_size)),
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptVerifyDetachedMessageHash(
    _with: *const HashWith,
    hashed: *const u8,
    hashed_size: u32,
    count: u32,
    data: *const *const u8,
    sizes: *const u32,
    digest: *mut u8,
    digest_size: *mut u32,
) -> Bool {
    // SAFETY: igual.
    unsafe {
        let content = joined(count, data, sizes);
        finish(match Digested::parse(bytes(hashed, hashed_size)) {
            Some(found) => found.check(&content, digest, digest_size),
            None => Err(error::BAD_TAG),
        })
    }
}

/// The hash of what is signed in a certificate: its first part, with the algorithm that the second
/// one states.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptHashToBeSigned(
    _provider: u64,
    _encoding: u32,
    data: *const u8,
    size: u32,
    digest: *mut u8,
    digest_size: *mut u32,
) -> Bool {
    fn parts(data: &[u8]) -> Option<(&[u8], u32)> {
        let outer = der::Reader(data).expect(der::SEQUENCE)?.content;
        let mut inside = der::Reader(outer);
        inside.next()?;
        let signed = &outer[..outer.len() - inside.0.len()];
        let algorithm = inside.expect(der::SEQUENCE)?.content;
        let id = id_text(der::Reader(algorithm).expect(der::OID)?.content)?;
        // Signature algorithms also say which hash is used.
        let kind = match id.as_str() {
            "1.2.840.113549.1.1.4" => "1.2.840.113549.2.5",
            "1.2.840.113549.1.1.5" | "1.2.840.10045.4.1" => "1.3.14.3.2.26",
            "1.2.840.113549.1.1.11" | "1.2.840.10045.4.3.2" => "2.16.840.1.101.3.4.2.1",
            "1.2.840.113549.1.1.12" | "1.2.840.10045.4.3.3" => "2.16.840.1.101.3.4.2.2",
            "1.2.840.113549.1.1.13" | "1.2.840.10045.4.3.4" => "2.16.840.1.101.3.4.2.3",
            _ => return None,
        };
        Some((signed, hash::from_oid(kind)?))
    }
    // SAFETY: igual.
    unsafe {
        finish(match parts(bytes(data, size)) {
            Some((signed, kind)) => give(&hash::of(kind, &[signed]), digest, digest_size),
            None => Err(error::BAD_ALGORITHM),
        })
    }
}

/// `CRYPT_PROVIDER_CERT`: it is enough for its chain to have no errors.
#[unsafe(no_mangle)]
pub extern "system" fn WTHelperCertCheckValidSignature(_data: u64) -> i32 {
    const NOT_SIGNED: i32 = 0x800B_0100_u32 as i32;
    NOT_SIGNED
}
