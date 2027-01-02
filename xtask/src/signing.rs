//! The signature of the drivers that windrost publishes: a catalog (`.cat`) with the hash of each file,
//! signed with the key that only the repository of the drivers has. windrost knows the other half,
//! `crypt32/raices/drivers.pem`, and installs without asking what leads to it.
//!
//! The list is written here; whoever signs it is `openssl`, which comes with Git.

use crate::{Result, digest, root};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

/// The secret of the repository, and the variable in which its workflow gives it: the key and its
/// certificate, one after the other.
const SECRET: &str = "DRIVERS_KEY";
const REPOSITORY: &str = "dcapape/windrost-drivers";

const INTEGER: u8 = 0x02;
const BIT_STRING: u8 = 0x03;
const OCTET_STRING: u8 = 0x04;
const OID: u8 = 0x06;
const UTC_TIME: u8 = 0x17;
const SEQUENCE: u8 = 0x30;
const SET: u8 = 0x31;
const FIRST: u8 = 0xA0;

// The identifiers, already encoded.
const SHA256: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01];
const RSA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01];
const SIGNED_DATA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x02];
const CONTENT_KIND: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x09, 0x03];
const MESSAGE_DIGEST: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x09, 0x04];
/// 1.3.6.1.4.1.311.10.1: a list of trust.
const LIST: &[u8] = &[0x2B, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x0A, 0x01];
/// 1.3.6.1.4.1.311.12.1.1 and .3: that it is a catalog, and that its files are named by their SHA-256.
const CATALOG: &[u8] = &[0x2B, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x0C, 0x01, 0x01];
const MEMBER: &[u8] = &[0x2B, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x0C, 0x01, 0x03];
/// 1.3.6.1.4.1.311.2.1.4, .15 and .25: the hash of a file, which is a program or is not.
const HASH: &[u8] = &[0x2B, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x02, 0x01, 0x04];
const PROGRAM: &[u8] = &[0x2B, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x02, 0x01, 0x0F];
const OTHER: &[u8] = &[0x2B, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x02, 0x01, 0x19];

fn item(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let content = parts.concat();
    let mut all = vec![tag];
    match content.len() {
        size @ 0..0x80 => all.push(size as u8),
        size => {
            let bytes = (size as u32).to_be_bytes();
            let bytes = &bytes[bytes.iter().take_while(|&&byte| byte == 0).count()..];
            all.push(0x80 | bytes.len() as u8);
            all.extend(bytes);
        }
    }
    all.extend(content);
    all
}

fn sequence(parts: &[&[u8]]) -> Vec<u8> {
    item(SEQUENCE, parts)
}

fn algorithm(id: &[u8]) -> Vec<u8> {
    const NULL: &[u8] = &[5, 0];
    sequence(&[&item(OID, &[id]), NULL])
}

fn attribute(id: &[u8], value: &[u8]) -> Vec<u8> {
    sequence(&[&item(OID, &[id]), &item(SET, &[value])])
}

/// The tag, the whole and the content of the first element, and what comes after it.
fn split(data: &[u8]) -> Option<(u8, &[u8], &[u8], &[u8])> {
    let (&tag, rest) = data.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (size, rest) = match first {
        0..=0x7F => (first.into(), rest),
        0x81..=0x84 => {
            let (bytes, rest) = rest.split_at_checked(usize::from(first) - 0x80)?;
            let size = bytes
                .iter()
                .fold(0, |all, &byte| all << 8 | usize::from(byte));
            (size, rest)
        }
        _ => return None,
    };
    let (content, rest) = rest.split_at_checked(size)?;
    Some((tag, &data[..data.len() - rest.len()], content, rest))
}

/// Who issued a certificate and its number, as whoever signs is named.
fn name(certificate: &[u8]) -> Option<Vec<u8>> {
    let (_, _, whole, _) = split(certificate)?;
    let (_, _, inside, _) = split(whole)?;
    let (tag, number, _, mut rest) = split(inside)?;
    let mut number = number;
    if tag == FIRST {
        (_, number, _, rest) = split(rest)?;
    }
    let (_, _, _, rest) = split(rest)?;
    let (_, issuer, _, _) = split(rest)?;
    Some(sequence(&[issuer, number]))
}

/// What is hashed of a program: all of it, except for what changes when it is signed.
fn program(file: &[u8]) -> Option<Vec<u8>> {
    const OPTIONAL_HEADER: usize = 24;
    let word = |at: usize| {
        let bytes = file.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize)
    };
    let start = word(0x3C).filter(|_| file.starts_with(b"MZ"))?;
    if file.get(start..start + 4)? != b"PE\0\0" {
        return None;
    }
    let checksum = start + OPTIONAL_HEADER + 64;
    let entry = start + OPTIONAL_HEADER + 112 + 4 * 8;
    // Only those of 64 bits can be drivers here, and one that is already signed needs no catalog.
    let is_good = word(start + OPTIONAL_HEADER)? & 0xFFFF == 0x20B && word(entry)? == 0;
    is_good.then(|| {
        [
            &file[..checksum],
            &file[checksum + 4..entry],
            &file[entry + 8..],
        ]
        .concat()
    })
}

fn member(file: &[u8]) -> Vec<u8> {
    let program = program(file);
    let hash = digest::sha256(program.as_deref().unwrap_or(file));
    // `SpcLink`, to a file without a name.
    let link = item(0xA2, &[&item(0x80, &[])]);
    let kind = match program {
        Some(_) => {
            let place = item(FIRST, &[&link]);
            let data = sequence(&[&item(BIT_STRING, &[&[0]]), &place]);
            sequence(&[&item(OID, &[PROGRAM]), &data])
        }
        None => sequence(&[&item(OID, &[OTHER]), &link]),
    };
    let hash = item(OCTET_STRING, &[&hash]);
    let whole = sequence(&[&kind, &sequence(&[&algorithm(SHA256), &hash])]);
    sequence(&[&hash, &item(SET, &[&attribute(HASH, &whole)])])
}

/// `YYMMDDhhmmssZ`.
fn now() -> Result<String> {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let (days, rest) = (seconds / 86400, seconds % 86400);
    // The years start in March, so that the day that is sometimes there is the last one.
    let days = days + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + u64::from(month <= 2);
    let (hour, minute, second) = (rest / 3600, rest / 60 % 60, rest % 60);
    Ok(format!(
        "{:02}{month:02}{day:02}{hour:02}{minute:02}{second:02}Z",
        year % 100
    ))
}

/// The list of a catalog, without signing.
fn list(files: &[Vec<u8>], when: &str) -> Vec<u8> {
    let mut members: Vec<Vec<u8>> = files.iter().map(|file| member(file)).collect();
    members.sort();
    members.dedup();
    let members = members.concat();
    let id = digest::sha256(&members);
    sequence(&[
        &sequence(&[&item(OID, &[CATALOG])]),
        &item(OCTET_STRING, &[&id[..16]]),
        &item(UTC_TIME, &[when.as_bytes()]),
        &algorithm(MEMBER),
        &sequence(&[&members]),
    ])
}

/// `sign` gives the RSA signature with SHA-256 of what it is given.
fn catalog(
    files: &[Vec<u8>],
    when: &str,
    certificate: &[u8],
    sign: impl FnOnce(&[u8]) -> Result<Vec<u8>>,
) -> Result<Vec<u8>> {
    let list = list(files, when);
    let (_, _, content, _) = split(&list).ok_or("the list is not right")?;
    let hash = item(OCTET_STRING, &[&digest::sha256(content)]);
    let kind = item(OID, &[LIST]);
    let attributes = [
        attribute(CONTENT_KIND, &kind),
        attribute(MESSAGE_DIGEST, &hash),
    ]
    .concat();
    let signature = sign(&item(SET, &[&attributes]))?;
    let signer = sequence(&[
        &item(INTEGER, &[&[1]]),
        &name(certificate).ok_or("the certificate is not right")?,
        &algorithm(SHA256),
        &item(FIRST, &[&attributes]),
        &algorithm(RSA),
        &item(OCTET_STRING, &[&signature]),
    ]);
    let data = sequence(&[
        &item(INTEGER, &[&[1]]),
        &item(SET, &[&algorithm(SHA256)]),
        &sequence(&[&kind, &item(FIRST, &[&list])]),
        &item(FIRST, &[certificate]),
        &item(SET, &[&signer]),
    ]);
    Ok(sequence(&[
        &item(OID, &[SIGNED_DATA]),
        &item(FIRST, &[&data]),
    ]))
}

// --- With `openssl` ---

/// A folder for as long as the key is needed.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Result<Self> {
        let name = format!("windrost-key-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir(&folder)?;
        Ok(Self(folder))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!(
                "{} could not be deleted, and it has a key: {error}",
                self.0.display()
            );
        }
    }
}

/// The one of Git, if there is no other one.
fn openssl() -> Command {
    const OF_GIT: &str = r"C:\Program Files\Git\mingw64\bin\openssl.exe";
    match Path::new(OF_GIT).exists() {
        true => Command::new(OF_GIT),
        false => Command::new("openssl"),
    }
}

fn run(command: &mut Command, input: &[u8]) -> Result<Vec<u8>> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("{command:?}: {error}"))?;
    // Closing it is what tells it that there is no more.
    child
        .stdin
        .take()
        .ok_or("it cannot be written to")?
        .write_all(input)?;
    let output = child.wait_with_output()?;
    match output.status.success() {
        true => Ok(output.stdout),
        false => Err(String::from_utf8_lossy(&output.stderr).into_owned().into()),
    }
}

/// What signs the packages, if there is a key.
pub struct Signer {
    folder: Folder,
    certificate: Vec<u8>,
}

impl Signer {
    pub fn from_environment() -> Result<Option<Self>> {
        match std::env::var(SECRET) {
            Ok(key) if !key.trim().is_empty() => Self::new(&key).map(Some),
            _ => Ok(None),
        }
    }

    fn new(key: &str) -> Result<Self> {
        let folder = Folder::new()?;
        fs::write(folder.0.join("key.pem"), key)?;
        let arguments = ["x509", "-in", "key.pem", "-outform", "DER"];
        let certificate = run(openssl().current_dir(&folder.0).args(arguments), &[])?;
        Ok(Self {
            folder,
            certificate,
        })
    }

    pub fn catalog(&self, files: &[Vec<u8>]) -> Result<Vec<u8>> {
        let sign = |data: &[u8]| {
            let arguments = ["dgst", "-sha256", "-sign", "key.pem"];
            run(openssl().current_dir(&self.folder.0).args(arguments), data)
        };
        catalog(files, &now()?, &self.certificate, sign)
    }
}

/// The certificate that windrost knows, and the key with its own, which that one vouches for.
fn make() -> Result<(Vec<u8>, Vec<u8>)> {
    /// Ten years.
    const DAYS: &str = "3650";
    let folder = Folder::new()?;
    let call = |arguments: &[&str]| run(openssl().current_dir(&folder.0).args(arguments), &[]);
    fs::write(
        folder.0.join("own.cnf"),
        "[req]\ndistinguished_name = name\nprompt = no\n[name]\nCN = windrost drivers\n\
         [root]\nbasicConstraints = critical, CA:TRUE, pathlen:0\nkeyUsage = critical, keyCertSign\n\
         subjectKeyIdentifier = hash\n\
         [signer]\nbasicConstraints = critical, CA:FALSE\nkeyUsage = critical, digitalSignature\n\
         extendedKeyUsage = codeSigning\nsubjectKeyIdentifier = hash\nauthorityKeyIdentifier = keyid\n",
    )?;
    call(&[
        "req",
        "-x509",
        "-newkey",
        "rsa:3072",
        "-nodes",
        "-sha256",
        "-days",
        DAYS,
        "-config",
        "own.cnf",
        "-extensions",
        "root",
        "-subj",
        "/CN=windrost drivers root",
        "-keyout",
        "root.key",
        "-out",
        "root.pem",
    ])?;
    call(&[
        "req",
        "-newkey",
        "rsa:3072",
        "-nodes",
        "-sha256",
        "-config",
        "own.cnf",
        "-keyout",
        "signer.key",
        "-out",
        "signer.csr",
    ])?;
    call(&[
        "x509",
        "-req",
        "-in",
        "signer.csr",
        "-CA",
        "root.pem",
        "-CAkey",
        "root.key",
        "-CAcreateserial",
        "-sha256",
        "-days",
        DAYS,
        "-extfile",
        "own.cnf",
        "-extensions",
        "signer",
        "-out",
        "signer.pem",
    ])?;
    let read = |name: &str| fs::read(folder.0.join(name));
    Ok((
        read("root.pem")?,
        [read("signer.key")?, read("signer.pem")?].concat(),
    ))
}

/// `cargo xtask drivers-key`: makes the key, gives it to GitHub and forgets it. The key that vouches for it
/// is not kept anywhere, so nobody can make another one that windrost trusts.
pub fn new_key() -> Result {
    let place = root().join("usuario/crypt32/raices/drivers.pem");
    if !fs::read(&place)?.is_empty() {
        return Err(format!(
            "{} already has one. Emptying it makes windrost stop trusting what it has signed",
            place.display()
        )
        .into());
    }
    let (own, secret) = make()?;
    let mut command = Command::new("gh");
    command.args(["secret", "set", SECRET, "--repo", REPOSITORY]);
    run(&mut command, &secret)?;
    fs::write(&place, own)?;
    println!("The key is in the secrets of {REPOSITORY}, as {SECRET}, and nowhere else.");
    println!(
        "windrost will trust it with {}, which can be published.",
        place.display()
    );
    Ok(())
}

/// `cargo xtask drivers-key <folder>`: one for tests, which stays there. windrost only trusts it while its
/// `root.pem` takes the place of `drivers.pem`, which must not be published like that.
pub fn new_test_key(folder: &Path) -> Result {
    let (own, secret) = make()?;
    fs::write(folder.join("root.pem"), own)?;
    Ok(fs::write(folder.join("key.pem"), secret)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths() {
        assert_eq!(item(SEQUENCE, &[]), [0x30, 0]);
        let long = item(SEQUENCE, &[&[7; 300]]);
        assert_eq!(long[..4], [0x30, 0x82, 1, 44]);
        assert_eq!(split(&long).unwrap().2, [7; 300]);
    }

    /// What is signed of a catalog.
    fn signed(whole: &[u8]) -> Option<&[u8]> {
        let after = |data| Some(split(data)?.3);
        let inside = |data| Some(split(data)?.2);
        let data = inside(inside(after(inside(whole)?)?)?)?;
        let list = inside(after(after(data)?)?)?;
        inside(inside(after(list)?)?)
    }

    /// `openssl` has to understand it and say that the signature is good.
    #[test]
    fn signed_by_openssl() {
        let (own, secret) = make().unwrap();
        let signer = Signer::new(str::from_utf8(&secret).unwrap()).unwrap();
        let files = [b"[Version]".to_vec(), b"something else".to_vec()];
        let whole = signer.catalog(&files).unwrap();
        let folder = &signer.folder.0;
        fs::write(folder.join("root.pem"), own).unwrap();
        // It does not know how to take out of it what is not plain data: it has to be given.
        let verify = |whole: &[u8]| {
            fs::write(folder.join("one.cat"), whole).unwrap();
            fs::write(folder.join("content"), signed(whole).unwrap()).unwrap();
            let arguments = "smime -verify -binary -inform DER -in one.cat -content content \
                             -CAfile root.pem -purpose any";
            let arguments = arguments.split_whitespace();
            run(openssl().current_dir(folder).args(arguments), &[])
        };
        let content = verify(&whole).unwrap();
        let hash = digest::sha256(&files[1]);
        assert!(content.windows(32).any(|part| part == hash));
        // One that has been changed is not good.
        let mut changed = whole;
        let at = changed.windows(32).position(|part| part == hash).unwrap();
        changed[at] ^= 1;
        assert!(verify(&changed).is_err());
    }
}
