//! The functions of the places from which something is installed.

use crate::products::chosen_product;
use crate::record::{Patch, Place, Product, Sources, context};
use crate::run::needed;
use crate::text::{Letter, give, given, or_empty, put};
use crate::{code, error};
use installer::Answer;
use installer::validate::is_guid;

/// What `dwOptions` carries: what the code is of, and which kind of place.
mod option {
    pub const PATCH: u32 = 0x4000_0000;
    pub const NETWORK: u32 = 1;
    pub const URL: u32 = 2;
    pub const MEDIA: u32 = 4;
    pub const KINDS: u32 = 7;
}

/// Those of a product or of a patch, for the one that is asked.
unsafe fn chosen<L: Letter>(
    what: *const L,
    sid: *const L,
    context: i32,
    options: u32,
) -> Answer<Sources> {
    if options & !(option::PATCH | option::KINDS) != 0 {
        return Err(error::INVALID_PARAMETER);
    }
    if options & option::PATCH == 0 {
        // SAFETY: the caller guarantees the texts.
        return Ok(unsafe { chosen_product(what, sid, context) }?.sources());
    }
    // SAFETY: the same.
    let (patch, sid) = unsafe { (needed(what)?.to_uppercase(), given(sid)) };
    if !is_guid(&patch) {
        return Err(error::INVALID_PARAMETER);
    }
    let owners = crate::record::Owner::chosen(sid.as_deref(), context as u32)?;
    let products = owners.iter().flat_map(|owner| owner.products());
    let found = products.into_iter().find_map(|product: Product| {
        let patches: Vec<Patch> = product.patches();
        let patch = patches.into_iter().find(|one| one.code == patch)?;
        Some(Sources::of_patch(&product, &patch))
    });
    found.ok_or(error::UNKNOWN_PATCH)
}

fn place(options: u32) -> Answer<Place> {
    match options & option::KINDS {
        option::NETWORK => Ok(Place::Network),
        option::URL => Ok(Place::Url),
        _ => Err(error::INVALID_PARAMETER),
    }
}

/// The old functions say a user by their name, or nothing for what is of the computer.
unsafe fn old<L: Letter>(product: *const L, user: *const L, reserved: u32) -> Answer<Sources> {
    // SAFETY: the caller guarantees the texts.
    unsafe {
        let user = or_empty(user);
        if reserved != 0 {
            return Err(error::INVALID_PARAMETER);
        }
        if user.is_empty() {
            return Ok(Product::known(&needed(product)?)?.sources());
        }
        let own = std::env::var("USERNAME").unwrap_or_default();
        let name = user.rsplit('\\').next().unwrap_or("");
        // Those of others can only be asked for by their identifier.
        match name.eq_ignore_ascii_case(&own) {
            true => {
                let context = context::USER as i32;
                Ok(chosen_product(product, std::ptr::null(), context)?.sources())
            }
            false => Err(error::ACCESS_DENIED),
        }
    }
}

// --- The old ones ---

pub unsafe fn source_list_clear_all<L: Letter>(
    product: *const L,
    user: *const L,
    reserved: u32,
) -> u32 {
    // SAFETY: the caller guarantees the texts.
    let sources = unsafe { old(product, user, reserved) };
    code(sources.and_then(|sources| clear(&sources, Place::Network)))
}

pub unsafe fn source_list_add_source<L: Letter>(
    product: *const L,
    user: *const L,
    reserved: u32,
    source: *const L,
) -> u32 {
    // SAFETY: the caller guarantees the texts.
    unsafe {
        let add = || old(product, user, reserved)?.add(Place::Network, &needed(source)?, 0);
        code(add())
    }
}

/// The next time, they are all tried from the start.
pub unsafe fn source_list_force_resolution<L: Letter>(
    product: *const L,
    user: *const L,
    reserved: u32,
) -> u32 {
    // SAFETY: the caller guarantees the texts.
    let sources = unsafe { old(product, user, reserved) };
    code(sources.and_then(|sources| sources.forget_last()))
}

// --- The new ones ---

fn clear(sources: &Sources, place: Place) -> Answer {
    sources.set_list(place, &[])?;
    match sources.last() {
        Some((kind, _)) if kind == place.letter() => sources.forget_last(),
        _ => Ok(()),
    }
}

pub unsafe fn source_list_add_source_ex<L: Letter>(
    what: *const L,
    sid: *const L,
    context: i32,
    options: u32,
    source: *const L,
    index: u32,
) -> u32 {
    // SAFETY: the caller guarantees the texts.
    unsafe {
        let add = || {
            let (place, source) = (place(options)?, needed(source)?);
            chosen(what, sid, context, options)?.add(place, &source, index as usize)
        };
        code(add())
    }
}

pub unsafe fn source_list_clear_source<L: Letter>(
    what: *const L,
    sid: *const L,
    context: i32,
    options: u32,
    source: *const L,
) -> u32 {
    // SAFETY: the caller guarantees the texts.
    unsafe {
        let remove = || {
            let (place, source) = (place(options)?, needed(source)?);
            chosen(what, sid, context, options)?.remove(place, &source)
        };
        code(remove())
    }
}

pub unsafe fn source_list_clear_all_ex<L: Letter>(
    what: *const L,
    sid: *const L,
    context: i32,
    options: u32,
) -> u32 {
    // SAFETY: the caller guarantees the texts.
    unsafe {
        let clear_all = || {
            let sources = chosen(what, sid, context, options)?;
            if options & option::KINDS == option::MEDIA {
                for (number, ..) in sources.disks() {
                    sources.remove_disk(number);
                }
                return Ok(());
            }
            clear(&sources, place(options)?)
        };
        code(clear_all())
    }
}

pub unsafe fn source_list_force_resolution_ex<L: Letter>(
    what: *const L,
    sid: *const L,
    context: i32,
    options: u32,
) -> u32 {
    // SAFETY: the caller guarantees the texts.
    let sources = unsafe { chosen(what, sid, context, options) };
    code(sources.and_then(|sources| sources.forget_last()))
}

pub unsafe fn source_list_enum_sources<L: Letter>(
    what: *const L,
    sid: *const L,
    context: i32,
    options: u32,
    index: u32,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the texts and the room.
    unsafe {
        let find = || {
            if !target.is_null() && size.is_null() {
                return Err(error::INVALID_PARAMETER);
            }
            let place = place(options)?;
            let all = chosen(what, sid, context, options)?.list(place);
            let found = all.into_iter().nth(index as usize);
            found.ok_or(error::NO_MORE_ITEMS)
        };
        match find() {
            Ok(source) => give(&source, target, size),
            Err(error) => error,
        }
    }
}

pub unsafe fn source_list_get_info<L: Letter>(
    what: *const L,
    sid: *const L,
    context: i32,
    options: u32,
    name: *const L,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the texts and the room.
    unsafe {
        let find = || {
            if options & option::KINDS != 0 || !target.is_null() && size.is_null() {
                return Err(error::INVALID_PARAMETER);
            }
            let name = needed(name)?;
            let sources = chosen(what, sid, context, options)?;
            let last = sources.last();
            Ok(match name.as_str() {
                "MediaPackagePath" | "DiskPrompt" => sources.media_text(&name).unwrap_or_default(),
                "LastUsedSource" => last.map_or(String::new(), |(_, path)| path),
                "LastUsedType" => last.map_or(String::new(), |(kind, _)| kind.into()),
                "PackageName" => sources.package_name().unwrap_or_default(),
                _ => return Err(error::UNKNOWN_PROPERTY),
            })
        };
        match find() {
            Ok(text) => give(&text, target, size),
            Err(error) => error,
        }
    }
}

pub unsafe fn source_list_set_info<L: Letter>(
    what: *const L,
    sid: *const L,
    context: i32,
    options: u32,
    name: *const L,
    value: *const L,
) -> u32 {
    // SAFETY: the caller guarantees the texts.
    unsafe {
        let set = || {
            let (name, value) = (needed(name)?, given(value).ok_or(error::INVALID_PARAMETER)?);
            let sources = chosen(what, sid, context, options)?;
            if name == "LastUsedSource" {
                return sources.set_last(place(options)?, &value);
            }
            if options & option::KINDS != 0 {
                return Err(error::INVALID_PARAMETER);
            }
            match name.as_str() {
                "MediaPackagePath" | "DiskPrompt" => sources.set_media_text(&name, &value),
                "PackageName" => sources.set_package_name(&value),
                _ => Err(error::UNKNOWN_PROPERTY),
            }
        };
        code(set())
    }
}

// --- Disks ---

pub unsafe fn source_list_enum_media_disks<L: Letter>(
    what: *const L,
    sid: *const L,
    context: i32,
    options: u32,
    index: u32,
    number: *mut u32,
    label: *mut L,
    label_size: *mut u32,
    prompt: *mut L,
    prompt_size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the texts, the place and the room.
    unsafe {
        let find = || {
            let is_wrong = !label.is_null() && label_size.is_null()
                || !prompt.is_null() && prompt_size.is_null();
            if is_wrong {
                return Err(error::INVALID_PARAMETER);
            }
            let all = chosen(what, sid, context, options)?.disks();
            let found = all.into_iter().nth(index as usize);
            found.ok_or(error::NO_MORE_ITEMS)
        };
        match find() {
            Ok((found, name, text)) => {
                put(number, found);
                let first = give(&name, label, label_size);
                let second = give(&text, prompt, prompt_size);
                first.max(second)
            }
            Err(error) => error,
        }
    }
}

pub unsafe fn source_list_add_media_disk<L: Letter>(
    what: *const L,
    sid: *const L,
    context: i32,
    options: u32,
    number: u32,
    label: *const L,
    prompt: *const L,
) -> u32 {
    // SAFETY: the caller guarantees the texts.
    unsafe {
        let add = || {
            let (label, prompt) = (given(label), given(prompt));
            // Neither missing and empty are the same.
            let is_empty = |text: &Option<String>| text.as_deref() == Some("");
            if number == 0 || is_empty(&label) || is_empty(&prompt) {
                return Err(error::INVALID_PARAMETER);
            }
            let sources = chosen(what, sid, context, options)?;
            let (label, prompt) = (label.unwrap_or_default(), prompt.unwrap_or_default());
            sources.add_disk(number, &label, &prompt)
        };
        code(add())
    }
}

pub unsafe fn source_list_clear_media_disk<L: Letter>(
    what: *const L,
    sid: *const L,
    context: i32,
    options: u32,
    number: u32,
) -> u32 {
    // SAFETY: the caller guarantees the texts.
    let sources = unsafe { chosen(what, sid, context, options) };
    code(sources.map(|sources| sources.remove_disk(number)))
}
