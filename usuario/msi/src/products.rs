//! The functions that say what is installed.

use crate::record::{Owner, Product, context};
use crate::run::{Wanted, install_again};
use crate::text::{CODE, Letter, give, give_known, given, or_empty, put};
use crate::{code, error, state};
use installer::Answer;
use installer::validate::is_guid;
use std::path::Path;

/// The room of the name of a feature, with its null.
const FEATURE: u32 = 39;

/// A code that someone gives, in capital letters.
unsafe fn given_code<L: Letter>(text: *const L) -> Answer<String> {
    // SAFETY: the caller guarantees the text.
    let text = unsafe { or_empty(text) }.to_uppercase();
    is_guid(&text)
        .then_some(text)
        .ok_or(error::INVALID_PARAMETER)
}

/// The product that someone asks about, as whoever runs this sees it.
unsafe fn given_product<L: Letter>(text: *const L) -> Answer<Product> {
    // SAFETY: the caller guarantees the text.
    let code = unsafe { given_code(text) }?;
    Product::find(&code).ok_or(error::UNKNOWN_PRODUCT)
}

/// That of a user, or that of the computer.
pub unsafe fn chosen_product<L: Letter>(
    product: *const L,
    sid: *const L,
    context: i32,
) -> Answer<Product> {
    // SAFETY: the caller guarantees the texts.
    let (code, sid) = unsafe { (given_code(product)?, given(sid)) };
    // Only one of them.
    if !(context as u32).is_power_of_two() {
        return Err(error::INVALID_PARAMETER);
    }
    let owners = Owner::chosen(sid.as_deref(), context as u32)?;
    let mut found = owners.iter().filter_map(|owner| owner.product(&code));
    found.next().ok_or(error::UNKNOWN_PRODUCT)
}

/// What those that list say besides the code.
unsafe fn give_owner<L: Letter>(
    owner: &Owner,
    context: *mut i32,
    sid: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the room.
    unsafe {
        put(context, owner.context());
        if sid.is_null() && size.is_null() {
            return error::SUCCESS;
        }
        give(&owner.sid, sid, size)
    }
}

// --- Products ---

pub unsafe fn enum_products<L: Letter>(index: u32, target: *mut L) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let all = Owner::visible().into_iter().rev();
    let mut all = all.flat_map(|owner| owner.products());
    match all.nth(index as usize) {
        Some(product) => {
            // SAFETY: the caller guarantees the room of a code.
            unsafe { give_known(&product.code, target, CODE) };
            error::SUCCESS
        }
        None => error::NO_MORE_ITEMS,
    }
}

pub unsafe fn enum_products_ex<L: Letter>(
    product: *const L,
    sid: *const L,
    context: u32,
    index: u32,
    target: *mut L,
    found_context: *mut i32,
    found_sid: *mut L,
    size: *mut u32,
) -> u32 {
    let find = || {
        // SAFETY: the caller guarantees the texts.
        let (wanted, sid) = unsafe { (given(product), given(sid)) };
        if wanted
            .as_ref()
            .is_some_and(|code| !is_guid(&code.to_uppercase()))
            || !found_sid.is_null() && size.is_null()
        {
            return Err(error::INVALID_PARAMETER);
        }
        let owners = Owner::chosen(sid.as_deref(), context)?;
        let mut all = owners.iter().flat_map(|owner| match &wanted {
            Some(code) => owner.product(code).into_iter().collect(),
            None => owner.products(),
        });
        let missing = match (&wanted, index) {
            (Some(_), 0) => error::UNKNOWN_PRODUCT,
            _ => error::NO_MORE_ITEMS,
        };
        all.nth(index as usize).ok_or(missing)
    };
    match find() {
        // SAFETY: the caller guarantees the room.
        Ok(product) => unsafe {
            give_known(&product.code, target, CODE);
            give_owner(&product.owner, found_context, found_sid, size)
        },
        Err(error) => error,
    }
}

pub unsafe fn enum_related_products<L: Letter>(
    family: *const L,
    reserved: u32,
    index: u32,
    target: *mut L,
) -> u32 {
    let find = || {
        // SAFETY: the caller guarantees the text.
        let family = unsafe { given_code(family) }?;
        if reserved != 0 || target.is_null() {
            return Err(error::INVALID_PARAMETER);
        }
        let all = crate::engine::journal::Journal::all().into_iter();
        let mut all = all.filter(|one| one.family.eq_ignore_ascii_case(&family));
        all.nth(index as usize).ok_or(error::NO_MORE_ITEMS)
    };
    match find() {
        Ok(product) => {
            // SAFETY: the caller guarantees the room of a code.
            unsafe { give_known(&product.product, target, CODE) };
            error::SUCCESS
        }
        Err(error) => error,
    }
}

unsafe fn give_property<L: Letter>(
    product: Answer<Product>,
    name: *const L,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the text and the room.
    unsafe {
        let Some(name) = given(name) else {
            return error::INVALID_PARAMETER;
        };
        let found = product.and_then(|one| one.property(&name).ok_or(error::UNKNOWN_PROPERTY));
        match found {
            Ok(text) => give(&text, target, size),
            Err(error) => error,
        }
    }
}

pub unsafe fn get_product_info<L: Letter>(
    product: *const L,
    name: *const L,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the texts and the room.
    unsafe { give_property(given_product(product), name, target, size) }
}

pub unsafe fn get_product_info_ex<L: Letter>(
    product: *const L,
    sid: *const L,
    context: i32,
    name: *const L,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the texts and the room.
    unsafe { give_property(chosen_product(product, sid, context), name, target, size) }
}

pub unsafe fn query_product_state<L: Letter>(product: *const L) -> i32 {
    // SAFETY: the caller guarantees the text.
    match unsafe { given_product(product) } {
        Ok(_) => state::DEFAULT,
        Err(error::UNKNOWN_PRODUCT) => state::UNKNOWN,
        Err(_) => state::INVALID_ARGUMENT,
    }
}

pub unsafe fn is_product_elevated<L: Letter>(product: *const L, target: *mut i32) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees the text and the place.
    let found = unsafe { given_product(product) };
    code(found.map(|one| unsafe { put(target, one.owner.machine.into()) }))
}

// --- Who uses it ---

pub unsafe fn get_user_info<L: Letter>(
    product: *const L,
    user: *mut L,
    user_size: *mut u32,
    company: *mut L,
    company_size: *mut u32,
    number: *mut L,
    number_size: *mut u32,
) -> i32 {
    const MORE_DATA: i32 = -3;
    const INVALID_ARGUMENT: i32 = -2;
    const UNKNOWN: i32 = -1;
    const ABSENT: i32 = 0;
    const PRESENT: i32 = 1;
    // SAFETY: the caller guarantees the text and the room.
    unsafe {
        let product = match given_product(product) {
            Ok(product) => product,
            Err(error::UNKNOWN_PRODUCT) => return UNKNOWN,
            Err(_) => return INVALID_ARGUMENT,
        };
        let owner = product.get("RegOwner");
        if owner.is_empty() {
            return ABSENT;
        }
        let parts = [
            (owner, user, user_size),
            (product.get("RegCompany"), company, company_size),
            (product.get("ProductID"), number, number_size),
        ];
        let mut answer = PRESENT;
        for (text, target, size) in parts {
            match give(&text, target, size) {
                error::SUCCESS => {}
                error::MORE_DATA => answer = MORE_DATA,
                _ => return INVALID_ARGUMENT,
            }
        }
        answer
    }
}

/// Windows shows the window of the package that asks for it. Here whoever is using the computer is
/// noted down, if nobody was.
pub unsafe fn collect_user_info<L: Letter>(product: *const L) -> u32 {
    // SAFETY: the caller guarantees the text.
    let found = unsafe { given_product(product) };
    let note = found.and_then(|product| match product.get("RegOwner").is_empty() {
        true => product.register(&std::env::var("USERNAME").unwrap_or_default(), "", None),
        false => Ok(()),
    });
    code(note)
}

/// What is of a user when their account changes its identifier.
pub unsafe fn notify_sid_change<L: Letter>(old: *const L, new: *const L) -> u32 {
    // SAFETY: the caller guarantees the texts.
    match unsafe { (given(old), given(new)) } {
        (Some(old), Some(new)) if old.starts_with("S-") && new.starts_with("S-") => {
            code(Owner::rename(&old, &new))
        }
        _ => error::INVALID_PARAMETER,
    }
}

// --- Features ---

pub unsafe fn enum_features<L: Letter>(
    product: *const L,
    index: u32,
    target: *mut L,
    parent: *mut L,
) -> u32 {
    // SAFETY: the caller guarantees the text and the room.
    unsafe {
        let product = match given_product(product) {
            Ok(_) if target.is_null() => return error::INVALID_PARAMETER,
            Ok(product) => product,
            Err(error) => return error,
        };
        match product.features().get(index as usize) {
            Some(feature) => {
                give_known(&feature.name, target, FEATURE);
                give_known(&feature.parent, parent, FEATURE);
                error::SUCCESS
            }
            None => error::NO_MORE_ITEMS,
        }
    }
}

pub unsafe fn query_feature_state<L: Letter>(product: *const L, feature: *const L) -> i32 {
    // SAFETY: the caller guarantees the texts.
    unsafe {
        let Some(feature) = given(feature) else {
            return state::INVALID_ARGUMENT;
        };
        match given_product(product) {
            Ok(product) => product.feature(&feature).unwrap_or(state::UNKNOWN),
            Err(error::UNKNOWN_PRODUCT) => state::UNKNOWN,
            Err(_) => state::INVALID_ARGUMENT,
        }
    }
}

pub unsafe fn query_feature_state_ex<L: Letter>(
    product: *const L,
    sid: *const L,
    context: i32,
    feature: *const L,
    target: *mut i32,
) -> u32 {
    // SAFETY: the caller guarantees the texts and the place.
    unsafe {
        let Some(feature) = given(feature) else {
            return error::INVALID_PARAMETER;
        };
        let found = chosen_product(product, sid, context)
            .and_then(|product| product.feature(&feature).ok_or(error::UNKNOWN_FEATURE));
        code(found.map(|found| put(target, found)))
    }
}

pub unsafe fn get_feature_usage<L: Letter>(
    product: *const L,
    feature: *const L,
    count: *mut u32,
    day: *mut u16,
) -> u32 {
    // SAFETY: the caller guarantees the texts and the places.
    unsafe {
        let feature = or_empty(feature);
        let found = given_product(product).and_then(|product| {
            product.feature(&feature).ok_or(error::UNKNOWN_FEATURE)?;
            Ok(product.usage(&feature))
        });
        code(found.map(|(times, last)| {
            put(count, times);
            put(day, last);
        }))
    }
}

/// Today, as MS-DOS writes it: the years since 1980, the month and the day.
fn today() -> u16 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(time: *mut [u16; 8]);
    }
    let mut time = [0; 8];
    // SAFETY: they are the eight numbers of `SYSTEMTIME`.
    unsafe { GetLocalTime(&mut time) };
    let [year, month, _, day, ..] = time;
    year.saturating_sub(1980) << 9 | month << 5 | day
}

pub unsafe fn use_feature<L: Letter>(product: *const L, feature: *const L) -> i32 {
    // SAFETY: the same as in the other one.
    unsafe { use_feature_ex(product, feature, 0, 0) }
}

pub unsafe fn use_feature_ex<L: Letter>(
    product: *const L,
    feature: *const L,
    mode: u32,
    reserved: u32,
) -> i32 {
    /// Without looking whether what it installed is there.
    const NO_DETECTION: u32 = 0xFFFF_FFFE;
    if reserved != 0 || ![0, NO_DETECTION].contains(&mode) {
        return state::INVALID_ARGUMENT;
    }
    // SAFETY: the caller guarantees the texts.
    unsafe {
        let found = query_feature_state(product, feature);
        if let (state::LOCAL, Ok(product)) = (found, given_product(product)) {
            // Only whoever can write there counts.
            let _ = product.use_feature(&or_empty(feature), today());
        }
        found
    }
}

// --- Components ---

pub unsafe fn enum_components<L: Letter>(index: u32, target: *mut L) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let all = Owner::visible().into_iter();
    let mut all: Vec<String> = all.flat_map(|owner| owner.components()).collect();
    all.sort();
    all.dedup();
    match all.get(index as usize) {
        Some(component) => {
            // SAFETY: the caller guarantees the room of a code.
            unsafe { give_known(component, target, CODE) };
            error::SUCCESS
        }
        None => error::NO_MORE_ITEMS,
    }
}

pub unsafe fn enum_components_ex<L: Letter>(
    sid: *const L,
    context: u32,
    index: u32,
    target: *mut L,
    found_context: *mut i32,
    found_sid: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the text and the room.
    unsafe {
        let owners = match Owner::chosen(given(sid).as_deref(), context) {
            Ok(owners) => owners,
            Err(error) => return error,
        };
        let mut all = owners.iter().flat_map(|owner| {
            let components = owner.components().into_iter();
            components.map(move |component| (owner, component))
        });
        match all.nth(index as usize) {
            Some((owner, component)) => {
                give_known(&component, target, CODE);
                give_owner(owner, found_context, found_sid, size)
            }
            None => error::NO_MORE_ITEMS,
        }
    }
}

pub unsafe fn enum_clients<L: Letter>(component: *const L, index: u32, target: *mut L) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the same as in the other one.
    unsafe {
        let (none, no_sid, no_size) = (
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        let all = context::ALL;
        enum_clients_ex(
            component,
            std::ptr::null(),
            all,
            index,
            target,
            none,
            no_sid,
            no_size,
        )
    }
}

pub unsafe fn enum_clients_ex<L: Letter>(
    component: *const L,
    sid: *const L,
    context: u32,
    index: u32,
    target: *mut L,
    found_context: *mut i32,
    found_sid: *mut L,
    size: *mut u32,
) -> u32 {
    let find = || {
        // SAFETY: the caller guarantees the texts.
        let (component, sid) = unsafe { (given_code(component)?, given(sid)) };
        let owners = Owner::chosen(sid.as_deref(), context)?;
        let mut all = Vec::new();
        for owner in owners {
            let clients = owner.clients(&component).into_iter();
            all.extend(clients.map(|(product, _)| (owner.clone(), product)));
        }
        let missing = match all.is_empty() {
            true => error::UNKNOWN_COMPONENT,
            false => error::NO_MORE_ITEMS,
        };
        all.into_iter().nth(index as usize).ok_or(missing)
    };
    match find() {
        // SAFETY: the caller guarantees the room.
        Ok((owner, product)) => unsafe {
            give_known(&product, target, CODE);
            give_owner(&owner, found_context, found_sid, size)
        },
        Err(error) => error,
    }
}

pub unsafe fn get_product_code<L: Letter>(component: *const L, target: *mut L) -> u32 {
    // SAFETY: the same as in the other one.
    unsafe { enum_clients(component, 0, target) }
}

/// The path of a component, and whether it is there.
fn look(path: &str) -> i32 {
    // It may be a key of the registry: `02:\Software\…`, whose last part is a value or nothing.
    if path.as_bytes().get(2) == Some(&b':') {
        return state::LOCAL;
    }
    match Path::new(path).exists() {
        true => state::LOCAL,
        false => state::ABSENT,
    }
}

unsafe fn give_path<L: Letter>(path: &str, target: *mut L, size: *mut u32) -> i32 {
    // SAFETY: the caller guarantees the room.
    match unsafe { give(path, target, size) } {
        error::SUCCESS => look(path),
        error::MORE_DATA => state::MORE_DATA,
        _ => state::INVALID_ARGUMENT,
    }
}

pub unsafe fn get_component_path<L: Letter>(
    product: *const L,
    component: *const L,
    target: *mut L,
    size: *mut u32,
) -> i32 {
    // SAFETY: the caller guarantees the texts and the room.
    unsafe {
        let Ok(component) = given_code(component) else {
            return state::INVALID_ARGUMENT;
        };
        let path = given_product(product).map(|product| product.component(&component));
        match path {
            Ok(Some(path)) => give_path(&path, target, size),
            Ok(None) | Err(error::UNKNOWN_PRODUCT) => state::UNKNOWN,
            Err(_) => state::INVALID_ARGUMENT,
        }
    }
}

pub unsafe fn get_component_path_ex<L: Letter>(
    product: *const L,
    component: *const L,
    sid: *const L,
    context: i32,
    target: *mut L,
    size: *mut u32,
) -> i32 {
    // SAFETY: the caller guarantees the texts and the room.
    unsafe {
        let Ok(component) = given_code(component) else {
            return state::INVALID_ARGUMENT;
        };
        match chosen_product(product, sid, context).map(|one| one.component(&component)) {
            Ok(Some(path)) => give_path(&path, target, size),
            Ok(None) | Err(error::UNKNOWN_PRODUCT) => state::UNKNOWN,
            Err(_) => state::INVALID_ARGUMENT,
        }
    }
}

pub unsafe fn locate_component<L: Letter>(
    component: *const L,
    target: *mut L,
    size: *mut u32,
) -> i32 {
    // SAFETY: the caller guarantees the text and the room.
    unsafe {
        let Ok(component) = given_code(component) else {
            return state::INVALID_ARGUMENT;
        };
        let all = Owner::visible().into_iter();
        let all: Vec<_> = all.flat_map(|owner| owner.clients(&component)).collect();
        let found = all.iter().find(|(_, path)| look(path) == state::LOCAL);
        match found.or(all.first()) {
            Some((_, path)) => give_path(path, target, size),
            None => state::UNKNOWN,
        }
    }
}

pub unsafe fn query_component_state<L: Letter>(
    product: *const L,
    sid: *const L,
    context: i32,
    component: *const L,
    target: *mut i32,
) -> u32 {
    // SAFETY: the caller guarantees the texts and the place.
    unsafe {
        let find = || {
            let component = given_code(component)?;
            let product = chosen_product(product, sid, context)?;
            product
                .component(&component)
                .ok_or(error::UNKNOWN_COMPONENT)
        };
        code(find().map(|_| put(target, state::LOCAL)))
    }
}

// --- Those that are found by a name ---

pub unsafe fn enum_component_qualifiers<L: Letter>(
    category: *const L,
    index: u32,
    name: *mut L,
    name_size: *mut u32,
    text: *mut L,
    text_size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the text and the room.
    unsafe {
        let category = match given_code(category) {
            Ok(_) if name.is_null() || name_size.is_null() => return error::INVALID_PARAMETER,
            Ok(category) => category,
            Err(error) => return error,
        };
        let all = Owner::visible().into_iter();
        let all: Vec<_> = all.flat_map(|owner| owner.qualifiers(&category)).collect();
        if all.is_empty() {
            return error::UNKNOWN_COMPONENT;
        }
        let Some((found, [_, _, _, data])) = all.get(index as usize) else {
            return error::NO_MORE_ITEMS;
        };
        let first = give(found, name, name_size);
        let second = give(data, text, text_size);
        first.max(second)
    }
}

/// `INSTALLMODE`.
mod mode {
    /// Installs it if it is not.
    pub const DEFAULT: u32 = 0;
    pub const EXISTING: u32 = 0xFFFF_FFFF;
    pub const NO_DETECTION: u32 = 0xFFFF_FFFE;
    pub const NO_SOURCE: u32 = 0xFFFF_FFFD;
}

/// The path of a component, installing it again if it is not there and the mode says so.
fn provide(product: &str, feature: &str, component: &str, how: u32) -> Answer<String> {
    let product = Product::known(product)?;
    let is_there = match product.feature(feature) {
        Some(found) => found == state::LOCAL,
        None => return Err(error::UNKNOWN_FEATURE),
    };
    let found = product.component(component);
    let works = found
        .as_ref()
        .is_some_and(|path| look(path) == state::LOCAL);
    if how == mode::NO_DETECTION && is_there {
        return found.ok_or(error::UNKNOWN_COMPONENT);
    }
    if works && is_there {
        let _ = product.use_feature(feature, today());
        return found.ok_or(error::UNKNOWN_COMPONENT);
    }
    match how {
        mode::EXISTING | mode::NO_DETECTION => return Err(error::FILE_NOT_FOUND),
        mode::NO_SOURCE => return Err(error::SOURCE_ABSENT),
        _ => {}
    }
    let wanted = match is_there {
        true => Wanted::Same,
        false => Wanted::Add(feature.into()),
    };
    match install_again(&product.code, wanted, "") {
        error::SUCCESS | error::REBOOT_REQUIRED => {}
        error => return Err(error),
    }
    product.component(component).ok_or(error::UNKNOWN_COMPONENT)
}

unsafe fn give_provided<L: Letter>(path: Answer<String>, target: *mut L, size: *mut u32) -> u32 {
    match path {
        // SAFETY: the caller guarantees the room.
        Ok(path) => unsafe { give(&path, target, size) },
        Err(error) => error,
    }
}

pub unsafe fn provide_component<L: Letter>(
    product: *const L,
    feature: *const L,
    component: *const L,
    mode: u32,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the texts and the room.
    unsafe {
        let path = given_code(component).and_then(|component| {
            let feature = given(feature).ok_or(error::INVALID_PARAMETER)?;
            provide(&or_empty(product), &feature, &component, mode)
        });
        give_provided(path, target, size)
    }
}

pub unsafe fn provide_qualified_component<L: Letter>(
    category: *const L,
    name: *const L,
    mode: u32,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    let any = std::ptr::null();
    // SAFETY: the same as in the other one.
    unsafe { provide_qualified_component_ex(category, name, mode, any, 0, 0, target, size) }
}

pub unsafe fn provide_qualified_component_ex<L: Letter>(
    category: *const L,
    name: *const L,
    mode: u32,
    product: *const L,
    _: u32,
    _: u32,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the texts and the room.
    unsafe {
        let find = || {
            let category = given_code(category)?;
            let name = given(name).ok_or(error::INVALID_PARAMETER)?;
            let product = given(product);
            let all = Owner::visible().into_iter();
            let all: Vec<_> = all.flat_map(|owner| owner.qualifiers(&category)).collect();
            if all.is_empty() {
                return Err(error::UNKNOWN_COMPONENT);
            }
            let is_it = |found: &str, code: &str| {
                let is_of = |wanted: &String| wanted.eq_ignore_ascii_case(code);
                found.eq_ignore_ascii_case(&name) && product.as_ref().is_none_or(is_of)
            };
            let mut all = all.iter();
            let (_, [product, feature, component, _]) = all
                .find(|(found, [code, ..])| is_it(found, code))
                .ok_or(error::INDEX_ABSENT)?;
            provide(product, feature, component, mode)
        };
        give_provided(find(), target, size)
    }
}

/// The assemblies of .NET, which here no package installs.
pub unsafe fn provide_assembly<L: Letter>(
    name: *const L,
    _: *const L,
    how: u32,
    _: i32,
    _: *mut L,
    _: *mut u32,
) -> u32 {
    match name.is_null() || ![mode::DEFAULT, mode::EXISTING, mode::NO_DETECTION].contains(&how) {
        true => error::INVALID_PARAMETER,
        false => error::UNKNOWN_COMPONENT,
    }
}

/// The shortcuts that install what they open. Here the packages create ordinary ones.
pub unsafe fn get_shortcut_target<L: Letter>(
    path: *const L,
    _: *mut L,
    _: *mut L,
    _: *mut L,
) -> u32 {
    // SAFETY: the caller guarantees the text.
    match unsafe { given(path) } {
        Some(path) if Path::new(&path).is_file() => error::FUNCTION_FAILED,
        Some(_) => error::FILE_NOT_FOUND,
        None => error::INVALID_PARAMETER,
    }
}

/// Its format is not public, and none is written here.
pub unsafe fn get_product_info_from_script<L: Letter>(
    script: *const L,
    _: *mut L,
    _: *mut u16,
    _: *mut u32,
    _: *mut L,
    _: *mut u32,
    _: *mut L,
    _: *mut u32,
) -> u32 {
    match script.is_null() {
        true => error::INVALID_PARAMETER,
        false => error::CALL_NOT_IMPLEMENTED,
    }
}
