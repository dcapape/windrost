//! The private keys: the ones that are kept, and those that a `.pfx` file brings or takes away.

use super::*;

/// `CERT_KEY_PROV_INFO_PROP_ID`.
const PROVIDER: u32 = 2;

const KEEPER: &str = "Microsoft Software Key Storage Provider";

const WRONG_PASSWORD: u32 = 0x8007_0056;
const NOT_EXPORTABLE: u32 = 0x8009_000B;
const INVALID: u32 = 0x8007_0057;

/// `CRYPT_KEY_PROV_INFO`.
#[repr(C)]
struct Provider {
    container: *const u16,
    provider: *const u16,
    kind: u32,
    flags: u32,
    parameter_count: u32,
    parameters: usize,
    which: u32,
}

/// `NCryptKeyName`.
#[repr(C)]
pub struct KeyName {
    name: *const u16,
    algorithm: *const u16,
    which: u32,
    flags: u32,
}

unsafe fn from_wide(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: the caller gives one that ends in a null.
    let units = (0..).map(|at| unsafe { *text.add(at) });
    String::from_utf16_lossy(&units.take_while(|&unit| unit != 0).collect::<Vec<_>>())
}

/// A key of `ncrypt.dll`, which is released at the end.
struct Key<'a>(&'a Library, usize);

impl Drop for Key<'_> {
    fn drop(&mut self) {
        // SAFETY: it is its own, and nobody uses it afterwards.
        unsafe { (self.0.free)(self.1) };
    }
}

impl Key<'_> {
    fn property(&self, name: &str) -> Vec<u8> {
        let mut data = vec![0; 1024];
        let mut size = 0;
        // SAFETY: the size is that of the buffer, and the name ends in a null.
        let code = unsafe {
            let (target, room) = (data.as_mut_ptr(), data.len() as u32);
            (self.0.key_property)(self.1, wide(name).as_ptr(), target, room, &mut size, 0)
        };
        data.truncate(if code == 0 { size as usize } else { 0 });
        data
    }

    fn text(&self, name: &str) -> String {
        let data = self.property(name);
        let (units, _) = data.as_chunks();
        text(
            &units
                .iter()
                .map(|&unit| u16::from_le_bytes(unit))
                .collect::<Vec<_>>(),
        )
    }

    fn number(&self, name: &str) -> u32 {
        let data = self.property(name);
        data.first_chunk()
            .map_or(0, |&number| u32::from_le_bytes(number))
    }

    /// Signs something, and checks it with the public key of the certificate.
    fn goes_with(&self, one: &Certificate) -> bool {
        const PKCS1: u32 = 2;
        let library = self.0;
        let digest = [0x5A_u8; 32];
        let name = wide("SHA256");
        // `BCRYPT_PKCS1_PADDING_INFO`, which curves do not use.
        let padding = name.as_ptr();
        let is_rsa = self.text("Algorithm Group") == "RSA";
        let (padding, flags) = match is_rsa {
            true => (&raw const padding, PKCS1),
            false => (ptr::null(), 0),
        };
        let mut signature = vec![0; 2048];
        let (mut size, mut public) = (0, 0);
        // SAFETY: the sizes are those of each thing, and the key goes right after its algorithm.
        unsafe {
            let room = signature.len() as u32;
            let (from, to) = (digest.as_ptr(), signature.as_mut_ptr());
            let done = (library.sign)(self.1, padding, from, 32, to, room, &mut size, flags) == 0
                && (library.public)(X509, &one.info().key_algorithm, 0, 0, &mut public) != 0;
            done && {
                let to = signature.as_ptr();
                let code = (library.check)(public, padding, from, 32, to, size, flags);
                (library.free_public)(public);
                code == 0
            }
        }
    }
}

impl Library {
    fn provider(&self) -> std::result::Result<Key<'_>, u32> {
        let mut provider = 0;
        // SAFETY: the name ends in a null, and there is room for the handle.
        match unsafe { (self.open_provider)(&mut provider, wide(KEEPER).as_ptr(), 0) } {
            0 => Ok(Key(self, provider)),
            code => Err(code as u32),
        }
    }

    fn key(&self, name: &str, of_machine: bool) -> std::result::Result<Key<'_>, u32> {
        let provider = self.provider()?;
        let mut key = 0;
        let flags = SILENT | if of_machine { MACHINE_KEYS } else { 0 };
        // SAFETY: likewise.
        match unsafe { (self.open_key)(provider.1, &mut key, wide(name).as_ptr(), 0, flags) } {
            0 => Ok(Key(self, key)),
            code => Err(code as u32),
        }
    }

    /// `-key` and `-delkey`: those of the user and those of the machine.
    pub fn list_keys(&self, order: &str, wanted: Option<&str>) -> Result {
        let failed = |code| Err(wrong(order, code, ""));
        let provider = self.provider().or_else(failed)?;
        say!("  {KEEPER}:");
        let mut place = ptr::null_mut();
        let mut all = Vec::new();
        for flags in [0, MACHINE_KEYS] {
            loop {
                let mut found = ptr::null::<KeyName>();
                // SAFETY: each one is released with its function, as the place is.
                unsafe {
                    let flags = SILENT | flags;
                    if (self.each_key)(provider.1, ptr::null(), &mut found, &mut place, flags) != 0
                    {
                        break;
                    }
                    let one = &*found;
                    all.push((
                        from_wide(one.name),
                        from_wide(one.algorithm),
                        flags != SILENT,
                    ));
                    (self.free_buffer)(found.cast_mut().cast());
                }
            }
            // SAFETY: likewise.
            unsafe { (self.free_buffer)(place) };
            place = ptr::null_mut();
        }
        let is = |name: &str| wanted.is_none_or(|wanted| wanted.eq_ignore_ascii_case(name));
        all.retain(|(name, ..)| is(name));
        if all.is_empty() && wanted.is_some() {
            return Err(wrong(order, NO_KEY_SET, ""));
        }
        for (name, algorithm, of_machine) in all {
            let key = self.key(&name, of_machine).or_else(failed)?;
            if order == "delkey" {
                // SAFETY: it releases it, and that is why it is forgotten.
                let code = unsafe { (self.delete_key)(std::mem::ManuallyDrop::new(key).1, 0) };
                if code != 0 {
                    return Err(wrong(order, code as u32, ""));
                }
                say!("  {name} -- deleted");
                continue;
            }
            say!("  {name}");
            say!("  {}", key.text("Unique Name"));
            say!(
                "  {algorithm}{}",
                if of_machine { " (machine)" } else { "" }
            );
            say!("");
        }
        Ok(())
    }
}

const SILENT: u32 = 0x40;
const MACHINE_KEYS: u32 = 0x20;
const NO_KEY_SET: u32 = 0x8009_0016;

impl Certificate<'_> {
    /// Where its key is kept, and whether it is of the machine.
    fn key_place(&self) -> Option<(String, bool)> {
        let mut size = 0;
        // SAFETY: first the size is asked for, and then it has that size.
        unsafe {
            (self.0.property)(self.1, PROVIDER, ptr::null_mut(), &mut size);
            let mut data = vec![0_u64; (size as usize).div_ceil(8)];
            let target = data.as_mut_ptr().cast();
            if size < size_of::<Provider>() as u32
                || (self.0.property)(self.1, PROVIDER, target, &mut size) == 0
            {
                return None;
            }
            let info = &*data.as_ptr().cast::<Provider>();
            Some((from_wide(info.container), info.flags & MACHINE_KEYS != 0))
        }
    }

    /// The key it says it has, and whether it has to be released.
    fn key(&self) -> std::result::Result<(usize, bool), u32> {
        const ONLY_NEW: u32 = 0x4_0000;
        const QUIET: u32 = 0x40;
        let (mut key, mut which, mut is_mine) = (0, 0, 0);
        // SAFETY: there is room for each thing.
        let done = unsafe {
            let flags = ONLY_NEW | QUIET;
            (self.0.key_of)(self.1, flags, 0, &mut key, &mut which, &mut is_mine) != 0
        };
        done.then_some((key, is_mine != 0)).ok_or_else(last_error)
    }

    /// What is known of its private key. Nothing if it does not say that it has it.
    pub fn show_key(&self) {
        let place = self.key_place();
        if let Some((name, _)) = &place {
            say!("  Key Container = {name}");
        }
        let (handle, is_mine) = match self.key() {
            Ok(key) => key,
            Err(_) if place.is_none() => return,
            Err(code) => {
                say!("Missing stored keyset: {code:#x}");
                return;
            }
        };
        let key = std::mem::ManuallyDrop::new(Key(self.0, handle));
        if place.is_some() {
            say!("  Unique container name: {}", key.text("Unique Name"));
            say!("  Provider = {KEEPER}");
        }
        if key.number("Export Policy") == 0 {
            say!("Private key is NOT exportable");
        }
        match key.goes_with(self) {
            true => say!("Signature test passed"),
            false => say!("Signature test FAILED"),
        }
        if is_mine {
            drop(std::mem::ManuallyDrop::into_inner(key));
        }
    }
}

/// What goes after the names, between commas.
#[derive(Default, Debug, PartialEq)]
struct Modifiers {
    no_export: bool,
    no_certificate: bool,
    no_chain: bool,
    no_root: bool,
}

impl Modifiers {
    /// `None` if some of them is not one.
    fn parse(text: &str) -> Option<Self> {
        let mut found = Self::default();
        for one in text.split(',') {
            match one.to_lowercase().as_str() {
                "noexport" => found.no_export = true,
                "nocert" => found.no_certificate = true,
                "nochain" => found.no_chain = true,
                "noroot" => found.no_root = true,
                // What is always done.
                "exportencrypted" | "noprotect" | "encryptcert" | "noextendedproperties" => {}
                _ => return None,
            }
        }
        Some(found)
    }
}

/// The store, which may not be said, the names and the modifiers, which may not be there either.
fn split(arguments: &[String], names: usize) -> Option<(&str, &[String], Modifiers)> {
    let (rest, modifiers) = match arguments.split_last() {
        Some((last, rest)) if rest.len() >= names && Modifiers::parse(last).is_some() => {
            (rest, Modifiers::parse(last)?)
        }
        _ => (arguments, Modifiers::default()),
    };
    match rest.len().checked_sub(names)? {
        0 => Some(("My", rest, modifiers)),
        1 => Some((&rest[0], &rest[1..], modifiers)),
        _ => None,
    }
}

fn asked(order: &str, question: &str) -> std::result::Result<String, ordenes::Failure> {
    let answer = ordenes::secret::ask(question).map_err(|error| not_read(order, error))?;
    let missing = "There is no console to ask for the password: use -p before the verb.";
    answer.ok_or_else(|| wrong(order, INVALID, missing))
}

impl Library {
    /// The certificates of a `.pfx` with their keys, which are kept or not. `None` if it is
    /// something else.
    fn unpack(
        &self,
        order: &str,
        data: &[u8],
        options: &super::Options,
        flags: u32,
    ) -> Option<Result<Vec<Certificate<'_>>>> {
        let blob = Blob {
            size: data.len() as u32,
            data: data.as_ptr(),
        };
        // SAFETY: `blob` is of `data`, which lasts during the calls, and the texts end in a null.
        unsafe {
            if (self.is_pfx)(&blob) == 0 {
                return None;
            }
            let accepts = |text: &str| (self.unlocks)(&blob, wide(text).as_ptr(), 0) != 0;
            let password = match &options.password {
                Some(password) => password.clone(),
                None if accepts("") => String::new(),
                None => match asked(order, "Enter PFX password: ") {
                    Ok(password) => password,
                    Err(failure) => return Some(Err(failure)),
                },
            };
            let store = (self.import)(&blob, wide(&password).as_ptr(), flags);
            Some(match store {
                0 => Err(wrong(order, last_error(), "")),
                store => Ok(self.all(store)),
            })
        }
    }

    /// For `-dump`: what it has inside, without keeping anything.
    pub fn dump_pfx(&self, order: &str, data: &[u8], options: &super::Options) -> Option<Result> {
        const EXPORTABLE: u32 = 1;
        const DO_NOT_KEEP: u32 = 0x8000;
        let all = match self.unpack(order, data, options, EXPORTABLE | DO_NOT_KEEP)? {
            Ok(all) => all,
            Err(failure) => return Some(Err(failure)),
        };
        for (index, one) in all.iter().enumerate() {
            say!("================ Certificate {index} ================");
            one.show_short();
            one.show_key();
            say!("");
        }
        Some(Ok(()))
    }

    pub fn import_pfx(&self, arguments: &[String], options: &super::Options) -> Result {
        const ORDER: &str = "importpfx";
        const EXPORTABLE: u32 = 1;
        const OF_MACHINE: u32 = 0x20;
        let failed = |code| Err(wrong(ORDER, code, ""));
        let bad = || wrong(ORDER, INVALID, "Those arguments are not understood.");
        let (name, files, modifiers) = split(arguments, 1).ok_or_else(bad)?;
        let data = fs::read(&files[0]).map_err(|error| not_read(ORDER, error))?;
        let mut flags = if modifiers.no_export { 0 } else { EXPORTABLE };
        if !options.user {
            flags |= OF_MACHINE;
        }
        // Before keeping any key: if the store cannot be opened, they would be left loose.
        let store = self.open_store(name, options, 0);
        if store == 0 {
            return failed(last_error());
        }
        let all = self.unpack(ORDER, &data, options, flags);
        let all = all.unwrap_or_else(|| Err(wrong(ORDER, 0x8009_310B, "")))?;
        for one in &all {
            let has_key = one.key_place().is_some();
            let place = match () {
                _ if has_key && modifiers.no_certificate => continue,
                _ if has_key => name,
                _ if modifiers.no_chain => continue,
                _ if one.is_root() && one.is_authority() => {
                    if modifiers.no_root {
                        continue;
                    }
                    "Root"
                }
                _ if one.is_authority() => "CA",
                _ => name,
            };
            let store = match place == name {
                true => store,
                false => self.open_store(place, options, 0),
            };
            if store == 0 {
                return failed(last_error());
            }
            say!("{}", title(place));
            self.add_to(store, place, one, options).or_else(failed)?;
        }
        Ok(())
    }

    pub fn export_pfx(&self, arguments: &[String], options: &super::Options) -> Result {
        const ORDER: &str = "exportpfx";
        const OPEN_EXISTING: u32 = 0x4000;
        const READ_ONLY: u32 = 0x8000;
        const KEYS: u32 = 4;
        const MEMORY: usize = 2;
        const ALWAYS: u32 = 4;
        let failed = |code| Err(wrong(ORDER, code, ""));
        let bad = || wrong(ORDER, INVALID, "Those arguments are not understood.");
        let (name, rest, modifiers) = split(arguments, 2).ok_or_else(bad)?;
        let (wanted, path) = (&rest[0], &rest[1]);
        if fs::exists(path).unwrap_or(false) && !options.force {
            return Err(wrong(ORDER, 0x8007_0050, "The file exists."));
        }
        let store = self.open_store(name, options, OPEN_EXISTING | READ_ONLY);
        if store == 0 {
            return failed(last_error());
        }
        say!("{}", title(name));
        let all = self.all(store).into_iter().enumerate();
        let found: Vec<_> = all.filter(|(at, one)| one.is(wanted, *at)).collect();
        let Some((at, one)) = found.first() else {
            return failed(NOT_FOUND);
        };
        say!("================ Certificate {at} ================");
        one.show_short();
        one.show_key();
        let (key, is_mine) = one.key().map_err(|code| wrong(ORDER, code, ""))?;
        let own = std::mem::ManuallyDrop::new(Key(self, key));
        let can_leave = own.number("Export Policy") != 0;
        if is_mine {
            drop(std::mem::ManuallyDrop::into_inner(own));
        }
        if !can_leave {
            return failed(NOT_EXPORTABLE);
        }

        let password = match &options.password {
            Some(password) => password.clone(),
            None => {
                let first = asked(
                    ORDER,
                    &format!("Enter new password for output file {path}: "),
                )?;
                if asked(ORDER, "Confirm new password: ")? != first {
                    return Err(wrong(
                        ORDER,
                        WRONG_PASSWORD,
                        "The passwords are not the same.",
                    ));
                }
                first
            }
        };
        // The certificate first, and then those that lead to its root.
        // SAFETY: the certificate is valid.
        let mut chosen = vec![Certificate(self, unsafe { (self.copy)(one.1) })];
        if !modifiers.no_chain {
            chosen.extend(self.issuers(one, modifiers.no_root));
        }
        // SAFETY: the sizes are those of each thing, and the certificates are valid.
        let whole = unsafe {
            let store = (self.open)(MEMORY, 0, 0, 0, ptr::null());
            for one in &chosen {
                (self.add)(store, one.1, ALWAYS, ptr::null_mut());
            }
            let mut blob = Blob {
                size: 0,
                data: ptr::null(),
            };
            let password = wide(&password);
            if (self.export)(store, &mut blob, password.as_ptr(), 0, KEYS) == 0 {
                return failed(last_error());
            }
            let mut whole = vec![0; blob.size as usize];
            blob.data = whole.as_mut_ptr();
            if (self.export)(store, &mut blob, password.as_ptr(), 0, KEYS) == 0 {
                return failed(last_error());
            }
            whole.truncate(blob.size as usize);
            whole
        };
        fs::write(path, whole).map_err(|error| not_read(ORDER, error))
    }

    /// `-repairstore`: looks for the key of a certificate that does not say where it is.
    pub fn repair(&self, order: &str, one: &Certificate) -> Result {
        // SAFETY: the certificate is valid.
        if unsafe { (self.find_key)(one.1, 0, 0) } == 0 {
            return Err(wrong(order, last_error(), ""));
        }
        one.show_key();
        Ok(())
    }
}
