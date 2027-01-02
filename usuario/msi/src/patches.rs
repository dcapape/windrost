//! The patches: what they are for, applying them and what is known about the applied ones.
//!
//! The ones that bring whole files are applied. Those that only bring the differences of each file
//! are not: how they are made is not public.

use crate::engine::{self, Order};
use crate::error;
use crate::products::chosen_product;
use crate::record::{Owner, Patch, Product};
use crate::records::keep_record;
use crate::run::{needed, split};
use crate::text::{CODE, Letter, give, give_known, given, or_empty, put};
use installer::database::{Cell, Database, Form};
use installer::package::Package;
use installer::summary::id;
use installer::transform::{check, property};
use installer::validate::is_guid;
use installer::view::Record;
use installer::{Answer, Result, Stop};
use std::path::Path;

/// `MSIPATCHSEQUENCEINFO`.
#[repr(C)]
pub struct PatchInfo<L> {
    data: *const L,
    kind: i32,
    order: u32,
    status: u32,
}

/// One that is in a package, with its files.
pub struct Applied {
    pub code: String,
    pub path: String,
    pub database: Database,
}

impl Applied {
    /// What is noted down about it.
    pub fn facts(&self) -> Vec<(&'static str, String)> {
        let about = |name: &str| metadata(&self.database, name);
        vec![
            ("DisplayName", about("DisplayName")),
            ("MoreInfoURL", about("MoreInfoURL")),
            (
                "Uninstallable",
                if about("AllowRemoval") == "1" {
                    "1"
                } else {
                    "0"
                }
                .into(),
            ),
            ("LUAEnabled", "0".into()),
            ("State", "1".into()),
            (
                "Transforms",
                self.database.summary.text(id::LAST_AUTHOR).into(),
            ),
        ]
    }
}

/// What a patch says about itself, in `MsiPatchMetadata`.
fn metadata(patch: &Database, name: &str) -> String {
    let find = || {
        let table = patch.tables.get("MsiPatchMetadata")?;
        let (property, value) = (table.column("Property")?, table.column("Value")?);
        let mut rows = table.rows.iter();
        let row = rows.find(|row| row.cells[property].as_text() == Some(name))?;
        Some(row.cells[value].show())
    };
    find().unwrap_or_default()
}

fn stop(code: u32, text: &str) -> Stop {
    Stop {
        code,
        text: text.into(),
    }
}

fn open(path: &str) -> Result<Database> {
    let patch = Database::open(Path::new(path)).map_err(|error| match error.kind() {
        std::io::ErrorKind::InvalidData => error::PATCH_INVALID,
        _ => error::PATCH_OPEN_FAILED,
    });
    patch
        .and_then(|patch| match patch.form {
            Form::Patch => Ok(patch),
            _ => Err(error::PATCH_INVALID),
        })
        .map_err(|code| stop(code, &format!("No se puede abrir el parche «{path}».")))
}

/// Its code, and those of the patches that it replaces.
fn codes(patch: &Database) -> Vec<String> {
    let all = patch.summary.text(id::REVISION).split('}');
    let all = all.map(|one| format!("{}}}", one.trim()).to_uppercase());
    all.filter(|one| is_guid(one)).collect()
}

/// Puts in a package the patches that its product already has and the new ones, except those that
/// are removed. Both are lists; the removed ones may be codes.
pub fn apply_all(package: &mut Package, new: &str, removed: &str) -> Result<Vec<Applied>> {
    let product = Product::find(package.property("ProductCode"));
    let recorded = product.map_or(Vec::new(), |product| product.patches());
    let mut out = Vec::new();
    for one in split(removed) {
        let code = match is_guid(&one.to_uppercase()) {
            true => one.to_uppercase(),
            false => codes(&open(&one)?).into_iter().next().unwrap_or_default(),
        };
        let found = recorded.iter().find(|patch| patch.code == code);
        let found =
            found.ok_or_else(|| stop(error::UNKNOWN_PATCH, "Ese parche no está puesto."))?;
        if found.get("Uninstallable") != "1" {
            let text = "Ese parche no se puede quitar.";
            return Err(stop(error::PATCH_REMOVAL_UNSUPPORTED, text));
        }
        out.push(code);
    }
    // Each one with whether it has just been given.
    let mut all: Vec<(Vec<String>, String, bool)> = Vec::new();
    for patch in recorded.iter().filter(|patch| !out.contains(&patch.code)) {
        let path = patch.get("LocalPackage");
        all.push((codes(&open(&path)?), path, false));
    }
    for path in split(new) {
        let own = codes(&open(&path)?);
        if own.is_empty() {
            return Err(stop(error::PATCH_INVALID, "El parche no dice cuál es."));
        }
        all.retain(|(other, ..)| other.first() != own.first());
        all.push((own, path, true));
    }
    let replaced: Vec<String> = all
        .iter()
        .flat_map(|(codes, ..)| codes.iter().skip(1).cloned())
        .collect();
    all.retain(|(codes, ..)| codes.first().is_some_and(|own| !replaced.contains(own)));
    let mut applied = Vec::new();
    for (codes, path, is_new) in all {
        match package.patch(Path::new(&path)) {
            Ok(database) => applied.push(Applied {
                code: codes[0].clone(),
                path,
                database,
            }),
            // The package is of another version than the one that was patched.
            Err(stop) if !is_new && stop.code == error::PATCH_TARGET => {}
            Err(stop) => return Err(stop),
        }
    }
    Ok(applied)
}

/// The installed products that some patches are for.
pub fn targets(list: &str) -> Result<Vec<Product>> {
    let mut found: Vec<Product> = Vec::new();
    for path in split(list) {
        let patch = open(&path)?;
        for code in patch.summary.text(id::TEMPLATE).split(';') {
            if let Some(product) = Product::find(code)
                && !found.iter().any(|one| one.code == product.code)
            {
                found.push(product);
            }
        }
    }
    match found.is_empty() {
        true => Err(stop(
            error::PATCH_TARGET,
            "El parche no es para nada de lo que hay instalado.",
        )),
        false => Ok(found),
    }
}

// --- Applying and removing them ---

unsafe fn change<L: Letter>(product: &str, name: &str, patches: String, line: *const L) -> u32 {
    // SAFETY: the caller guarantees the text.
    let line = unsafe { or_empty(line) };
    match engine::properties_from(&line) {
        Ok(mut properties) => {
            properties.push((name.into(), patches));
            engine::perform(Order::install(product, properties))
        }
        Err(error) => error,
    }
}

pub unsafe fn apply_patch<L: Letter>(
    patch: *const L,
    package: *const L,
    how: i32,
    line: *const L,
) -> u32 {
    const DEFAULT: i32 = 0;
    const NETWORK_IMAGE: i32 = 1;
    const SINGLE_INSTANCE: i32 = 2;
    // SAFETY: the caller guarantees the texts.
    unsafe {
        let (patch, package) = match needed(patch) {
            Ok(patch) => (patch, or_empty(package)),
            Err(error) => return error,
        };
        match how {
            DEFAULT => change("", "PATCH", patch, line),
            SINGLE_INSTANCE => match Product::known(&package) {
                Ok(product) => change(&product.code, "PATCH", patch, line),
                Err(error) => error,
            },
            // A package that is for installing from a network, whose files would be changed there.
            NETWORK_IMAGE if !package.is_empty() => error::PATCH_UNSUPPORTED,
            _ => error::INVALID_PARAMETER,
        }
    }
}

pub unsafe fn apply_multiple_patches<L: Letter>(
    list: *const L,
    product: *const L,
    line: *const L,
) -> u32 {
    // SAFETY: the caller guarantees the texts.
    unsafe {
        let find = || {
            let (list, product) = (needed(list)?, given(product));
            let product = match product {
                Some(code) => Product::known(&code)?.code,
                None => String::new(),
            };
            Ok((list, product))
        };
        match find() {
            Ok((list, product)) => change(&product, "PATCH", list, line),
            Err(error) => error,
        }
    }
}

pub unsafe fn remove_patches<L: Letter>(
    list: *const L,
    product: *const L,
    how: i32,
    line: *const L,
) -> u32 {
    const SINGLE_INSTANCE: i32 = 2;
    // SAFETY: the caller guarantees the texts.
    unsafe {
        let find = || {
            let (list, product) = (needed(list)?, needed(product)?);
            match how {
                SINGLE_INSTANCE => Ok((list, Product::known(&product)?.code)),
                _ => Err(error::INVALID_PARAMETER),
            }
        };
        match find() {
            Ok((list, product)) => change(&product, "MSIPATCHREMOVE", list, line),
            Err(error) => error,
        }
    }
}

// --- The applied ones ---

pub unsafe fn enum_patches<L: Letter>(
    product: *const L,
    index: u32,
    target: *mut L,
    transforms: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the text and the room.
    unsafe {
        if target.is_null() || transforms.is_null() || size.is_null() {
            return error::INVALID_PARAMETER;
        }
        let product = match Product::known(&or_empty(product)) {
            Ok(product) => product,
            Err(error) => return error,
        };
        match product.patches().get(index as usize) {
            Some(patch) => {
                give_known(&patch.code, target, CODE);
                give(&patch.get("Transforms"), transforms, size)
            }
            None => error::NO_MORE_ITEMS,
        }
    }
}

pub unsafe fn enum_patches_ex<L: Letter>(
    product: *const L,
    sid: *const L,
    context: u32,
    filter: u32,
    index: u32,
    target: *mut L,
    target_product: *mut L,
    found_context: *mut i32,
    found_sid: *mut L,
    size: *mut u32,
) -> u32 {
    /// Applied, superseded, obsolete and only registered. Here they are all of the first ones.
    const APPLIED: u32 = 1;
    const ALL: u32 = 15;
    // SAFETY: the caller guarantees the texts and the room.
    unsafe {
        let (product, sid) = (given(product), given(sid));
        let find = || {
            let is_wrong = product
                .as_ref()
                .is_some_and(|one| !is_guid(&one.to_uppercase()));
            if is_wrong
                || filter == 0
                || filter & !ALL != 0
                || !found_sid.is_null() && size.is_null()
            {
                return Err(error::INVALID_PARAMETER);
            }
            let owners = Owner::chosen(sid.as_deref(), context)?;
            let mut products = Vec::new();
            for owner in &owners {
                match &product {
                    Some(code) => products.extend(owner.product(code)),
                    None => products.extend(owner.products()),
                }
            }
            if product.is_some() && products.is_empty() {
                return Err(error::UNKNOWN_PRODUCT);
            }
            let all = products.into_iter().filter(|_| filter & APPLIED != 0);
            let mut all = all.flat_map(|product| {
                let patches = product.patches().into_iter();
                patches.map(move |patch| (product.clone(), patch))
            });
            all.nth(index as usize).ok_or(error::NO_MORE_ITEMS)
        };
        match find() {
            Ok((product, patch)) => {
                give_known(&patch.code, target, CODE);
                give_known(&product.code, target_product, CODE);
                put(found_context, product.owner.context());
                if found_sid.is_null() && size.is_null() {
                    return error::SUCCESS;
                }
                give(&product.owner.sid, found_sid, size)
            }
            Err(error) => error,
        }
    }
}

fn find_patch(product: &Product, code: &str) -> Answer<Patch> {
    let mut all = product.patches().into_iter();
    all.find(|patch| patch.code == code)
        .ok_or(error::UNKNOWN_PATCH)
}

unsafe fn given_patch<L: Letter>(patch: *const L) -> Answer<String> {
    // SAFETY: the caller guarantees the text.
    let code = unsafe { needed(patch) }?.to_uppercase();
    is_guid(&code)
        .then_some(code)
        .ok_or(error::INVALID_PARAMETER)
}

unsafe fn give_property<L: Letter>(
    patch: Answer<Patch>,
    name: *const L,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the text and the room.
    unsafe {
        let Some(name) = given(name) else {
            return error::INVALID_PARAMETER;
        };
        match patch.and_then(|one| one.property(&name).ok_or(error::UNKNOWN_PROPERTY)) {
            Ok(text) => give(&text, target, size),
            Err(error) => error,
        }
    }
}

pub unsafe fn get_patch_info<L: Letter>(
    patch: *const L,
    name: *const L,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the texts and the room.
    unsafe {
        let patch = given_patch(patch).and_then(|code| {
            let mut owners = Owner::visible().into_iter();
            let found = owners.find_map(|owner| {
                let mut products = owner.products().into_iter();
                products.find_map(|product| find_patch(&product, &code).ok())
            });
            found.ok_or(error::UNKNOWN_PATCH)
        });
        give_property(patch, name, target, size)
    }
}

pub unsafe fn get_patch_info_ex<L: Letter>(
    patch: *const L,
    product: *const L,
    sid: *const L,
    context: i32,
    name: *const L,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the texts and the room.
    unsafe {
        let patch = given_patch(patch).and_then(|code| {
            let product = chosen_product(product, sid, context)?;
            find_patch(&product, &code)
        });
        give_property(patch, name, target, size)
    }
}

// --- What they are for ---

/// One of the products that a patch is for. What is `None` is not looked at.
#[derive(Default)]
struct Target {
    code: Option<String>,
    family: Option<String>,
    language: Option<String>,
    version: Option<(String, Comparison)>,
}

/// How the version has to be, and how many of its parts count.
#[derive(Clone, Copy)]
struct Comparison {
    sign: &'static str,
    parts: usize,
}

const SIGNS: [(u32, &str); 5] = [
    (check::LESS, "LessThan"),
    (check::LESS_OR_EQUAL, "LessThanOrEqual"),
    (check::EQUAL, "Equal"),
    (check::GREATER_OR_EQUAL, "GreaterThanOrEqual"),
    (check::GREATER, "GreaterThan"),
];
const PARTS: [&str; 4] = ["None", "Major", "MajorMinor", "MajorMinorUpdate"];

impl Target {
    /// What the summary of one of the transforms of the patch says.
    fn of(transform: &installer::summary::Summary) -> Self {
        let checks = (transform.number(id::CHARACTER_COUNT).unwrap_or(0) as u32) >> 16;
        let has = |flag: u32| checks & flag != 0;
        let mut codes = transform.text(id::REVISION).split(';');
        let old = codes.next().unwrap_or("");
        let family = codes.nth(1).unwrap_or("");
        let (code, version) = old.split_at(old.find('}').map_or(0, |at| at + 1));
        let parts = match (has(check::UPDATE), has(check::MINOR), has(check::MAJOR)) {
            (true, ..) => 3,
            (_, true, _) => 2,
            (_, _, true) => 1,
            _ => 0,
        };
        let sign = SIGNS.iter().find(|(flag, _)| has(*flag));
        let template = transform.text(id::TEMPLATE);
        let language = template.split_once(';').map(|(_, rest)| rest.to_string());
        Self {
            code: has(check::PRODUCT).then(|| code.into()),
            family: has(check::UPGRADE_CODE).then(|| family.into()),
            language: language.filter(|_| has(check::LANGUAGE)),
            version: sign
                .filter(|_| parts > 0)
                .map(|(_, sign)| (version.into(), Comparison { sign, parts })),
        }
    }

    fn fits(&self, package: &Database) -> bool {
        let is = |wanted: &Option<String>, name: &str| {
            let own = property(package, name);
            wanted
                .as_ref()
                .is_none_or(|one| one.split(',').any(|one| one.eq_ignore_ascii_case(&own)))
        };
        let numbers = |text: &str| {
            let mut parts = text.split('.').map(|part| part.trim().parse::<u32>());
            [(); 3].map(|()| parts.next().and_then(|part| part.ok()).unwrap_or(0))
        };
        let in_order = self.version.as_ref().is_none_or(|(wanted, how)| {
            let own = numbers(&property(package, "ProductVersion"));
            let order = own[..how.parts].cmp(&numbers(wanted)[..how.parts]);
            match how.sign {
                "LessThan" => order.is_lt(),
                "LessThanOrEqual" => order.is_le(),
                "GreaterThanOrEqual" => order.is_ge(),
                "GreaterThan" => order.is_gt(),
                _ => order.is_eq(),
            }
        });
        in_order
            && is(&self.code, "ProductCode")
            && is(&self.family, "UpgradeCode")
            && is(&self.language, "ProductLanguage")
    }
}

/// Which patch it is, those that it replaces and what it is for.
struct About {
    codes: Vec<String>,
    targets: Vec<Target>,
    products: Vec<String>,
}

fn about(patch: &Database) -> About {
    let names = patch.summary.text(id::LAST_AUTHOR).split(';');
    let names = names.map(|name| name.trim_start_matches(':'));
    let own = names.filter(|name| !name.starts_with('#'));
    let summaries = own.filter_map(|name| patch.storages.get(name)?.summary());
    let products = patch.summary.text(id::TEMPLATE).split(';');
    About {
        codes: codes(patch),
        targets: summaries.map(|one| Target::of(&one)).collect(),
        products: products.map(String::from).collect(),
    }
}

fn escaped(text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    text.replace('>', "&gt;").replace('"', "&quot;")
}

/// As Microsoft describes it, for whoever has to decide without having the whole patch.
fn to_xml(about: &About) -> String {
    let code = about.codes.first().map_or("", String::as_str);
    let mut text = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?><MsiPatch \
         xmlns=\"http://www.microsoft.com/msi/patch_applicability.xsd\" \
         SchemaVersion=\"1.0.0.0\" PatchGUID=\"{code}\" MinMsiVersion=\"3\">"
    );
    for target in &about.targets {
        text += "<TargetProduct MinMsiVersion=\"3\">";
        let mut put = |name: &str, more: &str, value: &Option<String>| {
            if let Some(value) = value {
                let value = escaped(value);
                text += &format!("<{name} Validate=\"true\"{more}>{value}</{name}>");
            }
        };
        put("TargetProductCode", "", &target.code);
        if let Some((version, how)) = &target.version {
            let (sign, parts) = (how.sign, PARTS[how.parts]);
            let more = format!(" ComparisonType=\"{sign}\" ComparisonFilter=\"{parts}\"");
            put("TargetVersion", &more, &Some(version.clone()));
        }
        put("TargetLanguage", "", &target.language);
        put("UpgradeCode", "", &target.family);
        text += "</TargetProduct>";
    }
    for product in &about.products {
        text += &format!(
            "<TargetProductCode>{}</TargetProductCode>",
            escaped(product)
        );
    }
    for old in about.codes.iter().skip(1) {
        text += &format!("<ObsoletedPatch>{old}</ObsoletedPatch>");
    }
    text + "</MsiPatch>"
}

/// The elements with a name, each with its attributes and what it has inside.
fn elements<'a>(text: &'a str, name: &str) -> Vec<(&'a str, &'a str)> {
    let (start, end) = (format!("<{name}"), format!("</{name}>"));
    let (mut found, mut rest) = (Vec::new(), text);
    while let Some(at) = rest.find(&start) {
        rest = &rest[at + start.len()..];
        // Another one whose name starts the same.
        if !rest.starts_with([' ', '>', '/', '\t', '\r', '\n']) {
            continue;
        }
        let Some((attributes, after)) = rest.split_once('>') else {
            break;
        };
        rest = after;
        if let Some(attributes) = attributes.strip_suffix('/') {
            found.push((attributes, ""));
        } else if let Some((inside, after)) = after.split_once(&end) {
            found.push((attributes, inside));
            rest = after;
        }
    }
    found
}

fn attribute<'a>(attributes: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = attributes.split_once(&format!("{name}="))?;
    let quote = rest
        .chars()
        .next()
        .filter(|one| ['"', '\''].contains(one))?;
    rest[1..].split(quote).next()
}

fn from_xml(text: &str) -> Option<About> {
    let (head, body) = elements(text, "MsiPatch").into_iter().next()?;
    let own = attribute(head, "PatchGUID")?.to_uppercase();
    let plain = |text: &str| {
        let text = text.trim().replace("&lt;", "<").replace("&gt;", ">");
        text.replace("&quot;", "\"").replace("&amp;", "&")
    };
    // Those of each product also have the code inside, and they are not the ones of the end.
    let (mut products, mut targets) = (Vec::new(), Vec::new());
    for (_, inside) in elements(body, "TargetProduct") {
        let get = |name: &str| {
            let (attributes, value) = elements(inside, name).into_iter().next()?;
            let counts = attribute(attributes, "Validate").is_none_or(|one| one != "false");
            counts.then(|| (attributes, plain(value)))
        };
        let version = get("TargetVersion").map(|(attributes, value)| {
            let sign = attribute(attributes, "ComparisonType").unwrap_or("Equal");
            let sign = SIGNS.iter().find(|(_, one)| *one == sign);
            let parts = attribute(attributes, "ComparisonFilter").unwrap_or("None");
            let how = Comparison {
                sign: sign.map_or("Equal", |(_, one)| one),
                parts: PARTS.iter().position(|one| *one == parts).unwrap_or(0),
            };
            (value, how)
        });
        targets.push(Target {
            code: get("TargetProductCode").map(|(_, value)| value),
            family: get("UpgradeCode").map(|(_, value)| value),
            language: get("TargetLanguage").map(|(_, value)| value),
            version,
        });
    }
    let tail = body.rsplit("</TargetProduct>").next().unwrap_or(body);
    for (_, code) in elements(tail, "TargetProductCode") {
        products.push(plain(code));
    }
    let old = elements(tail, "ObsoletedPatch").into_iter();
    let codes = std::iter::once(own).chain(old.map(|(_, code)| plain(code).to_uppercase()));
    Some(About {
        codes: codes.collect(),
        targets,
        products,
    })
}

pub unsafe fn extract_patch_xml_data<L: Letter>(
    path: *const L,
    reserved: u32,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the text and the room.
    unsafe {
        let path = match needed(path) {
            Ok(path) if reserved == 0 => path,
            _ => return error::INVALID_PARAMETER,
        };
        match open(&path) {
            Ok(patch) => give(&to_xml(&about(&patch)), target, size),
            Err(stop) => stop.code,
        }
    }
}

/// `MSIPATCHDATATYPE`.
const FILE: i32 = 0;
const XML_PATH: i32 = 1;
const XML: i32 = 2;

fn read_about(data: &str, kind: i32) -> Answer<About> {
    match kind {
        FILE => open(data)
            .map(|patch| about(&patch))
            .map_err(|one| one.code),
        XML => from_xml(data).ok_or(error::INVALID_PATCH_XML),
        XML_PATH => {
            let data = std::fs::read(data).map_err(|_| error::FILE_NOT_FOUND)?;
            let text = match data.strip_prefix(b"\xFF\xFE") {
                Some(wide) => {
                    let wide = wide.as_chunks().0.iter();
                    String::from_utf16_lossy(
                        &wide.map(|two| u16::from_le_bytes(*two)).collect::<Vec<_>>(),
                    )
                }
                None => String::from_utf8_lossy(&data).into_owned(),
            };
            from_xml(&text).ok_or(error::INVALID_PATCH_XML)
        }
        _ => Err(error::INVALID_PARAMETER),
    }
}

/// Which of some patches can be applied to a package, and in which order.
unsafe fn decide<L: Letter>(package: &Database, count: u32, patches: *mut PatchInfo<L>) -> u32 {
    const NONE: u32 = u32::MAX;
    if count == 0 || patches.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees as many as it says, each with its text.
    let patches = unsafe { std::slice::from_raw_parts_mut(patches, count as usize) };
    let own = property(package, "ProductCode");
    let mut all = Vec::new();
    for patch in &*patches {
        // SAFETY: the same.
        let data = unsafe { needed(patch.data) };
        all.push(data.and_then(|data| read_about(&data, patch.kind)));
    }
    let replaced: Vec<String> = all
        .iter()
        .flatten()
        .flat_map(|one| one.codes.iter().skip(1).cloned())
        .collect();
    let mut order = 0;
    for (patch, about) in patches.iter_mut().zip(all) {
        patch.order = NONE;
        patch.status = match about {
            Err(error) => error,
            Ok(about) => {
                let is_for = about
                    .products
                    .iter()
                    .any(|one| one.eq_ignore_ascii_case(&own))
                    && (about.targets.is_empty()
                        || about.targets.iter().any(|one| one.fits(package)));
                let is_replaced = about
                    .codes
                    .first()
                    .is_some_and(|one| replaced.contains(one));
                if is_for && !is_replaced {
                    patch.order = order;
                    order += 1;
                }
                match is_for {
                    true => error::SUCCESS,
                    false => error::PATCH_TARGET,
                }
            }
        };
    }
    error::SUCCESS
}

pub unsafe fn determine_applicable_patches<L: Letter>(
    package: *const L,
    count: u32,
    patches: *mut PatchInfo<L>,
) -> u32 {
    // SAFETY: the caller guarantees the text and the patches.
    unsafe {
        let path = match needed(package) {
            Ok(path) => path,
            Err(error) => return error,
        };
        match Package::open(Path::new(&path)) {
            Ok(package) => decide(&package.database, count, patches),
            Err(stop) => stop.code,
        }
    }
}

pub unsafe fn determine_patch_sequence<L: Letter>(
    product: *const L,
    sid: *const L,
    context: i32,
    count: u32,
    patches: *mut PatchInfo<L>,
) -> u32 {
    // SAFETY: the caller guarantees the texts and the patches.
    unsafe {
        let open = || {
            let path = chosen_product(product, sid, context)?.get("LocalPackage");
            let package = Package::open(Path::new(&path));
            package.map_err(|_| error::BAD_CONFIGURATION)
        };
        match open() {
            Ok(package) => decide(&package.database, count, patches),
            Err(error) => error,
        }
    }
}

/// The files of a product that some patches change: a record for each, with its path.
pub unsafe fn get_patch_file_list<L: Letter>(
    product: *const L,
    list: *const L,
    count: *mut u32,
    target: *mut *mut u32,
) -> u32 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalAlloc(flags: u32, size: usize) -> *mut u32;
    }
    // SAFETY: the caller guarantees the texts and the places. Whoever asks for it frees the list.
    unsafe {
        let find = || {
            let list = needed(list)?;
            if count.is_null() || target.is_null() {
                return Err(error::INVALID_PARAMETER);
            }
            let product = Product::known(&needed(product)?)?;
            let path = product.get("LocalPackage");
            let package = Package::open(Path::new(&path));
            let mut package = package.map_err(|_| error::BAD_CONFIGURATION)?;
            changed_files(&product, &mut package, &list).map_err(|stop| stop.code)
        };
        let files = match find() {
            Ok(files) => files,
            Err(error) => return error,
        };
        let handles = GlobalAlloc(0, (files.len() * size_of::<u32>()).max(1));
        if handles.is_null() {
            return error::FUNCTION_FAILED;
        }
        for (at, file) in files.iter().enumerate() {
            let mut record = Record::new(0);
            record.cells[0] = Cell::text(file);
            handles.add(at).write(keep_record(record));
        }
        count.write(files.len() as u32);
        target.write(handles);
        error::SUCCESS
    }
}

fn changed_files(product: &Product, package: &mut Package, list: &str) -> Result<Vec<String>> {
    let about = |package: &mut Package| -> Result<Vec<(String, String, String)>> {
        let rows = package.rows("File")?;
        let text = |row: &installer::package::Row| {
            let number = |name| row.number(name).unwrap_or(0);
            let (sequence, size) = (number("Sequence"), number("FileSize"));
            let how = format!("{sequence} {size} {}", row.text("Version"));
            (row.text("File").into(), row.text("Component_").into(), how)
        };
        Ok(rows.iter().map(text).collect())
    };
    let before = about(package)?;
    for path in split(list) {
        package.patch(Path::new(&path))?;
    }
    let (after, components) = (about(package)?, package.rows("Component")?);
    let rows = package.rows("File")?;
    let mut files = Vec::new();
    for (row, one) in rows.iter().zip(&after) {
        if before.contains(one) {
            continue;
        }
        let mut components = components.iter();
        let component = components.find(|other| other.text("Component") == one.1);
        // Next to what represents its component.
        let path = component.and_then(|one| product.component(one.text("ComponentId")));
        let Some(path) = path.filter(|path| path.as_bytes().get(1) == Some(&b':')) else {
            continue;
        };
        let folder = &path[..path.rfind('\\').map_or(0, |at| at + 1)];
        let name = installer::package::long_name(row.text("FileName"));
        files.push(format!("{folder}{name}"));
    }
    Ok(files)
}
