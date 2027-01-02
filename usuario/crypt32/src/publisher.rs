//! Who has signed a program and whether to trust them: the certificate has to lead to one of the
//! roots that Microsoft accepts for signing programs, which are not Mozilla's.
//!
//! They come from the .NET SDK (`raices`), which uses them for the same thing outside Windows.

use crate::certificate::Data;
use crate::chain::{Request, Revocation, Usages};
use crate::der::{self, Reader};
use crate::message::reversed;
use crate::signed::{Algorithm, Signed, Signer};
use crate::{GetSystemTimeAsFileTime, error, hash, keys, system};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

/// What each root is accepted for: the same numbers as in `build.rs`.
pub const FOR_PROGRAMS: u8 = 1;
const FOR_DATES: u8 = 2;
/// Those of windrost itself, which are not accepted for programs.
pub const FOR_DRIVERS: u8 = 4;

const CODE_SIGNING: &str = "1.3.6.1.5.5.7.3.3";
const TIME_STAMPING: &str = "1.3.6.1.5.5.7.3.8";
/// The signature stops being valid with the certificate, even if it has a date.
const LIFETIME_SIGNING: &str = "1.3.6.1.4.1.311.10.3.13";

/// Signed with something that cannot be checked or that no longer protects.
const NOT_TRUSTED: u32 = 0x800B_0004;
const BAD_DIGEST: u32 = 0x8009_6010;
const REVOKED: u32 = 0x800B_010C;

pub struct Verdict {
    /// Zero if it is to be trusted.
    pub error: u32,
    /// From the signer's certificate up to the root, if it has been reached.
    pub path: Vec<Arc<Data>>,
    /// When it was signed, if someone vouches for it.
    pub signed: Option<i64>,
}

fn text(id: &[u8]) -> String {
    let mut text = der::oid_to_text(id).unwrap_or_default();
    text.pop();
    text
}

/// The roots for one thing that are named as the issuer of one of those certificates.
fn roots(wanted: u8, certificates: &[Arc<Data>]) -> Vec<Arc<Data>> {
    static ALL: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/raices.bin"));
    let mut found = Vec::new();
    let mut rest = ALL;
    while let [uses, a, b, c, d, after @ ..] = rest {
        let size = u32::from_le_bytes([*a, *b, *c, *d]) as usize;
        let Some((root, after)) = after.split_at_checked(size) else {
            break;
        };
        rest = after;
        if uses & wanted == 0 {
            continue;
        }
        if let Some(root) = Data::parse(root)
            && certificates
                .iter()
                .any(|one| one.issuer() == root.subject())
        {
            found.push(root);
        }
    }
    found
}

fn certificates(message: &Signed) -> Vec<Arc<Data>> {
    let all = message.certificates.iter();
    all.filter_map(|der| Data::parse(der)).collect()
}

fn of_signer(signer: &Signer, known: &[Arc<Data>]) -> Option<Arc<Data>> {
    let serial = reversed(signer.serial);
    known
        .iter()
        .find(|one| one.is_of(&signer.issuer, &serial))
        .cloned()
}

/// Whether the signature is that of the certificate and is of that kind of content, which is also
/// signed: otherwise, what was signed as one thing could be passed off as another.
fn check_signature(message: &Signed, signer: &Signer, own: &Data) -> Result<(), u32> {
    const CONTENT_KIND: &str = "1.2.840.113549.1.9.3";
    if keys::is_weak(signer.hash.id) {
        return Err(NOT_TRUSTED);
    }
    match keys::of(own).and_then(|key| keys::verify_signer(signer, message.hashed(), &key)) {
        Ok(()) => {}
        Err(error::BAD_ALGORITHM) => return Err(NOT_TRUSTED),
        Err(_) => return Err(BAD_DIGEST),
    }
    let kind = signer
        .signed
        .iter()
        .find(|one| text(one.id) == CONTENT_KIND);
    let kind = kind.and_then(|one| Reader(one.values.first()?).expect(der::OID));
    match kind {
        Some(kind) if kind.content == message.kind => Ok(()),
        _ => Err(NOT_TRUSTED),
    }
}

/// The date put on a signature by an authority that signs dates (RFC 3161). Without one that is to
/// be trusted, there is no date. The old kind, which uses SHA-1, does not count.
fn date(signer: &Signer) -> Option<i64> {
    const STAMP: &str = "1.3.6.1.4.1.311.3.3.1";
    const DATE_INFO: &str = "1.2.840.113549.1.9.16.1.4";
    let stamp = signer.unsigned.iter().find(|one| text(one.id) == STAMP)?;
    let message = Signed::parse(stamp.values.first()?)?;
    let [who] = &message.signers[..] else {
        return None;
    };
    if text(message.kind) != DATE_INFO {
        return None;
    }
    let mut others = certificates(&message);
    let own = of_signer(who, &others)?;
    check_signature(&message, who, &own).ok()?;

    // `TSTInfo`: the version, the policy, what is dated, the number and the date.
    let mut fields = Reader(Reader(message.hashed()).expect(der::SEQUENCE)?.content);
    fields.expect(der::INTEGER)?;
    fields.expect(der::OID)?;
    let mut dated = Reader(fields.expect(der::SEQUENCE)?.content);
    let algorithm = Algorithm::parse(dated.expect(der::SEQUENCE)?.content)?;
    let digest = dated.expect(der::OCTET_STRING)?.content;
    fields.expect(der::INTEGER)?;
    let when = fraction_removed(fields.expect(der::GENERALIZED_TIME)?.content)?;
    let number = hash::from_oid(&der::oid_to_text(algorithm.id)?)?;
    if keys::is_weak(algorithm.id) || hash::of(number, &[signer.signature]) != digest {
        return None;
    }
    let roots = roots(FOR_DATES, &others);
    others.retain(|one| !Arc::ptr_eq(one, &own));
    let (error, _) = lead(own, others, roots, TIME_STAMPING, when, None, true);
    (error == 0).then_some(when)
}

/// `20261230120000.123Z`, in Windows units and without the fraction.
fn fraction_removed(time: &[u8]) -> Option<i64> {
    const WHOLE: usize = 14;
    let (whole, rest) = time.split_at_checked(WHOLE)?;
    if rest != b"Z" && !(rest.starts_with(b".") && rest.ends_with(b"Z")) {
        return None;
    }
    let whole = [whole, b"Z"].concat();
    der::time(der::Item {
        tag: der::GENERALIZED_TIME,
        whole: &whole,
        content: &whole,
    })
}

/// Whether a certificate leads to one of those roots, and how.
fn lead(
    certificate: Arc<Data>,
    others: Vec<Arc<Data>>,
    mut roots: Vec<Arc<Data>>,
    usage: &str,
    time: i64,
    revocation: Option<Revocation>,
    accepts_added: bool,
) -> (u32, Vec<Arc<Data>>) {
    // `webpki` does not look at the dates of a root.
    let is_current = |root: &Arc<Data>| (root.not_before()..=root.not_after()).contains(&time);
    roots.retain(is_current);
    let mut added = match accepts_added {
        true => system::added("Root", false),
        false => Vec::new(),
    };
    added.retain(|root| root.is_self_issued() && is_current(root));
    let request = Request {
        certificate,
        others,
        roots: Some(roots),
        added,
        forbidden: system::added("Disallowed", false),
        time,
        revocation,
    };
    let outcome = request.check(&Usages::one(usage));
    (outcome.code(), outcome.path)
}

fn has_usage(certificate: &Data, wanted: &str) -> bool {
    const USAGES: &str = "2.5.29.37";
    let list = certificate.extension(USAGES);
    let list = list.and_then(|list| Reader(list).expect(der::SEQUENCE));
    let mut usages = der::elements(list.map_or(&[], |list| list.content));
    usages.any(|usage| text(usage.content) == wanted)
}

/// Whether the first signer of a message, whose content has already been compared with the
/// program, is to be trusted. `uses` says with which roots. Those that somebody has added to the computer
/// count as those for programs.
pub fn check(message: &Signed, revocation: Option<Revocation>, expires: bool, uses: u8) -> Verdict {
    const CHAIN_REVOKED: u32 = 0x8009_2010;
    let refused = |error| Verdict {
        error,
        path: Vec::new(),
        signed: None,
    };
    let mut others = certificates(message);
    let Some(signer) = message.signers.first() else {
        return refused(BAD_DIGEST);
    };
    let Some(own) = of_signer(signer, &others) else {
        return refused(BAD_DIGEST);
    };
    if let Err(error) = check_signature(message, signer, &own) {
        return refused(error);
    }
    let signed = date(signer);
    let mut now = 0;
    // SAFETY: it writes a number.
    unsafe { GetSystemTimeAsFileTime(&mut now) };
    let expires = expires || has_usage(&own, LIFETIME_SIGNING);
    let time = signed.filter(|_| !expires).unwrap_or(now as i64);
    let revocation = revocation.map(|how| Revocation { signed, ..how });
    let roots = roots(uses, &others);
    others.retain(|one| !Arc::ptr_eq(one, &own));
    let accepts_added = uses & FOR_PROGRAMS != 0;
    let (error, path) = lead(
        own,
        others,
        roots,
        CODE_SIGNING,
        time,
        revocation,
        accepts_added,
    );
    Verdict {
        error: match error {
            CHAIN_REVOKED => REVOKED,
            error => error,
        },
        path,
        signed,
    }
}
