//! Test of `msi.dll`: it makes packages with its own functions, installs them, changes their
//! features, patches them and removes them, and looks at what it says of each thing. Only on
//! windrost, because installing writes to the registry.

use ordenes::registry;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

type Handler = unsafe extern "system" fn(usize, u32, *const u16) -> i32;

#[repr(C)]
struct PatchInfo {
    data: *const u16,
    kind: i32,
    order: u32,
    status: u32,
}

#[link(name = "msi", kind = "raw-dylib")]
unsafe extern "system" {
    fn MsiOpenDatabaseW(path: *const u16, how: *const u16, database: *mut u32) -> u32;
    fn MsiDatabaseCommit(database: u32) -> u32;
    fn MsiDatabaseOpenViewW(database: u32, query: *const u16, view: *mut u32) -> u32;
    fn MsiDatabaseGetPrimaryKeysW(database: u32, table: *const u16, record: *mut u32) -> u32;
    fn MsiDatabaseIsTablePersistentW(database: u32, table: *const u16) -> i32;
    fn MsiDatabaseExportW(
        database: u32,
        table: *const u16,
        folder: *const u16,
        file: *const u16,
    ) -> u32;
    fn MsiDatabaseImportW(database: u32, folder: *const u16, file: *const u16) -> u32;
    fn MsiDatabaseGenerateTransformW(new: u32, old: u32, path: *const u16, a: i32, b: i32) -> u32;
    fn MsiCreateTransformSummaryInfoW(
        new: u32,
        old: u32,
        path: *const u16,
        forgiven: i32,
        checks: i32,
    ) -> u32;
    fn MsiDatabaseApplyTransformW(database: u32, path: *const u16, forgiven: i32) -> u32;
    fn MsiViewExecute(view: u32, record: u32) -> u32;
    fn MsiViewFetch(view: u32, record: *mut u32) -> u32;
    fn MsiViewGetColumnInfo(view: u32, what: i32, record: *mut u32) -> u32;
    fn MsiCreateRecord(count: u32) -> u32;
    fn MsiRecordSetStreamW(record: u32, field: u32, path: *const u16) -> u32;
    fn MsiRecordGetStringW(record: u32, field: u32, value: *mut u16, size: *mut u32) -> u32;
    fn MsiGetSummaryInformationW(
        database: u32,
        path: *const u16,
        changes: u32,
        summary: *mut u32,
    ) -> u32;
    fn MsiSummaryInfoSetPropertyW(
        summary: u32,
        id: u32,
        kind: u32,
        number: i32,
        time: *const u64,
        text: *const u16,
    ) -> u32;
    fn MsiSummaryInfoPersist(summary: u32) -> u32;
    fn MsiCloseHandle(handle: u32) -> u32;
    fn MsiCloseAllHandles() -> u32;
    fn MsiSetInternalUI(level: i32, window: *mut usize) -> i32;
    fn MsiSetExternalUIW(handler: Option<Handler>, filter: u32, context: usize) -> Option<Handler>;
    fn MsiInstallProductW(path: *const u16, line: *const u16) -> u32;
    fn MsiConfigureProductW(product: *const u16, level: i32, state: i32) -> u32;
    fn MsiConfigureFeatureW(product: *const u16, feature: *const u16, state: i32) -> u32;
    fn MsiReinstallProductW(product: *const u16, mode: u32) -> u32;
    fn MsiQueryProductStateW(product: *const u16) -> i32;
    fn MsiQueryFeatureStateW(product: *const u16, feature: *const u16) -> i32;
    fn MsiGetProductInfoW(
        product: *const u16,
        name: *const u16,
        value: *mut u16,
        size: *mut u32,
    ) -> u32;
    fn MsiEnumFeaturesW(
        product: *const u16,
        index: u32,
        feature: *mut u16,
        parent: *mut u16,
    ) -> u32;
    fn MsiEnumRelatedProductsW(family: *const u16, zero: u32, index: u32, product: *mut u16)
    -> u32;
    fn MsiEnumClientsW(component: *const u16, index: u32, product: *mut u16) -> u32;
    fn MsiGetComponentPathW(
        product: *const u16,
        component: *const u16,
        path: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn MsiLocateComponentW(component: *const u16, path: *mut u16, size: *mut u32) -> i32;
    fn MsiProvideComponentW(
        product: *const u16,
        feature: *const u16,
        component: *const u16,
        mode: u32,
        path: *mut u16,
        size: *mut u32,
    ) -> u32;
    fn MsiProvideQualifiedComponentW(
        category: *const u16,
        name: *const u16,
        mode: u32,
        path: *mut u16,
        size: *mut u32,
    ) -> u32;
    fn MsiUseFeatureW(product: *const u16, feature: *const u16) -> i32;
    fn MsiGetFeatureUsageW(
        product: *const u16,
        feature: *const u16,
        count: *mut u32,
        day: *mut u16,
    ) -> u32;
    fn MsiGetUserInfoW(
        product: *const u16,
        user: *mut u16,
        user_size: *mut u32,
        company: *mut u16,
        company_size: *mut u32,
        number: *mut u16,
        number_size: *mut u32,
    ) -> i32;
    fn MsiSourceListEnumSourcesW(
        product: *const u16,
        sid: *const u16,
        context: i32,
        options: u32,
        index: u32,
        source: *mut u16,
        size: *mut u32,
    ) -> u32;
    fn MsiSourceListAddSourceExW(
        product: *const u16,
        sid: *const u16,
        context: i32,
        options: u32,
        source: *const u16,
        index: u32,
    ) -> u32;
    fn MsiSourceListGetInfoW(
        product: *const u16,
        sid: *const u16,
        context: i32,
        options: u32,
        name: *const u16,
        value: *mut u16,
        size: *mut u32,
    ) -> u32;
    fn MsiOpenPackageExW(path: *const u16, options: u32, install: *mut u32) -> u32;
    fn MsiOpenProductW(product: *const u16, install: *mut u32) -> u32;
    fn MsiDoActionW(install: u32, action: *const u16) -> u32;
    fn MsiGetPropertyW(install: u32, name: *const u16, value: *mut u16, size: *mut u32) -> u32;
    fn MsiSetPropertyW(install: u32, name: *const u16, value: *const u16) -> u32;
    fn MsiEvaluateConditionW(install: u32, condition: *const u16) -> i32;
    fn MsiGetFeatureStateW(install: u32, feature: *const u16, now: *mut i32, then: *mut i32)
    -> u32;
    fn MsiSetFeatureStateW(install: u32, feature: *const u16, state: i32) -> u32;
    fn MsiGetFeatureCostW(
        install: u32,
        feature: *const u16,
        tree: i32,
        state: i32,
        cost: *mut i32,
    ) -> u32;
    fn MsiGetFeatureValidStatesW(install: u32, feature: *const u16, states: *mut u32) -> u32;
    fn MsiVerifyDiskSpace(install: u32) -> u32;
    fn MsiApplyPatchW(patch: *const u16, package: *const u16, kind: i32, line: *const u16) -> u32;
    fn MsiRemovePatchesW(
        patches: *const u16,
        product: *const u16,
        kind: i32,
        line: *const u16,
    ) -> u32;
    fn MsiEnumPatchesExW(
        product: *const u16,
        sid: *const u16,
        context: u32,
        filter: u32,
        index: u32,
        patch: *mut u16,
        target: *mut u16,
        found: *mut i32,
        found_sid: *mut u16,
        size: *mut u32,
    ) -> u32;
    fn MsiExtractPatchXMLDataW(patch: *const u16, zero: u32, xml: *mut u16, size: *mut u32) -> u32;
    fn MsiDetermineApplicablePatchesW(
        package: *const u16,
        count: u32,
        patches: *mut PatchInfo,
    ) -> u32;
    fn MsiGetPatchFileListW(
        product: *const u16,
        patches: *const u16,
        count: *mut u32,
        records: *mut *mut u32,
    ) -> u32;
    fn MsiBeginTransactionW(
        name: *const u16,
        attributes: u32,
        handle: *mut u32,
        event: *mut usize,
    ) -> u32;
    fn MsiEndTransaction(how: u32) -> u32;
    fn MsiGetFileHashW(path: *const u16, options: u32, hash: *mut [u32; 5]) -> u32;
    fn MsiGetFileVersionW(
        path: *const u16,
        version: *mut u16,
        size: *mut u32,
        language: *mut u16,
        language_size: *mut u32,
    ) -> u32;
    fn MsiEnableUIPreview(database: u32, preview: *mut u32) -> u32;
    fn MsiPreviewDialogW(preview: u32, dialog: *const u16) -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
}

const PRODUCT: &str = "{21111111-2222-3333-4444-555555555501}";
const FAMILY: &str = "{21111111-2222-3333-4444-5555555555FF}";
const PACKAGE: &str = "{21111111-2222-3333-4444-5555555555EE}";
const PATCH: &str = "{21111111-2222-3333-4444-5555555555DD}";
const CATEGORY: &str = "{21111111-2222-3333-4444-5555555555CC}";
const MAIN: &str = "{21111111-2222-3333-4444-5555555555A1}";
const EXTRA: &str = "{21111111-2222-3333-4444-5555555555A2}";
const TARGET: &str = r"C:\Users\usuario\AppData\Local\Programs\msi library\";
/// What the DLL of the package writes.
const SEEN: &str = r"C:\Users\usuario\msi-action.txt";

/// `INSTALLSTATE`.
const UNKNOWN: i32 = -1;
const ABSENT: i32 = 2;
const LOCAL: i32 = 3;
const INSTALLED: i32 = 5;
/// The context of what is only for the user.
const USER: i32 = 2;
const ALL: u32 = 7;

static FAILURES: AtomicU32 = AtomicU32::new(0);

fn check<T: PartialEq + std::fmt::Debug>(what: &str, found: T, expected: T) {
    if found == expected {
        println!("  ok: {what}");
    } else {
        FAILURES.fetch_add(1, Relaxed);
        println!("  WRONG: {what}: {found:?} instead of {expected:?}");
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

macro_rules! w {
    ($text:expr) => {
        wide($text.as_ref()).as_ptr()
    };
}

fn letters(text: &[u16]) -> String {
    let end = text.iter().position(|&one| one == 0);
    String::from_utf16_lossy(&text[..end.unwrap_or(text.len())])
}

/// Asks for a text, and gives it with the code.
fn ask(get: impl FnOnce(*mut u16, *mut u32) -> u32) -> (u32, String) {
    let (mut text, mut size) = ([0; 4096], 4096);
    let code = get(text.as_mut_ptr(), &mut size);
    (code, letters(&text))
}

struct Handle(u32);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it is a number.
        unsafe { MsiCloseHandle(self.0) };
    }
}

fn open(path: &Path, how: usize) -> Handle {
    let mut handle = 0;
    // SAFETY: the texts end in a null, and the ways of opening it are numbers.
    let code = unsafe { MsiOpenDatabaseW(w!(path.to_str().unwrap()), how as _, &mut handle) };
    assert_eq!(code, 0, "{}", path.display());
    Handle(handle)
}

const READ: usize = 0;
const CREATE: usize = 3;
const PATCH_FILE: usize = 32;

/// Runs a query. Those of a file go with it in the only mark.
fn run(database: &Handle, query: &str, file: Option<&Path>) -> u32 {
    let (mut view, mut record) = (0, 0);
    // SAFETY: the texts end in a null.
    unsafe {
        let code = MsiDatabaseOpenViewW(database.0, w!(query), &mut view);
        if code != 0 {
            return code;
        }
        if let Some(file) = file {
            record = MsiCreateRecord(1);
            MsiRecordSetStreamW(record, 1, w!(file.to_str().unwrap()));
        }
        let code = MsiViewExecute(view, record);
        MsiCloseHandle(view);
        MsiCloseHandle(record);
        code
    }
}

fn field(record: u32, field: u32) -> String {
    // SAFETY: there is as much room as it says.
    ask(|text, size| unsafe { MsiRecordGetStringW(record, field, text, size) }).1
}

fn query(database: &Handle, text: &str, columns: u32) -> Vec<String> {
    let (mut view, mut record, mut lines) = (0, 0, Vec::new());
    // SAFETY: the texts end in a null.
    unsafe {
        MsiDatabaseOpenViewW(database.0, w!(text), &mut view);
        MsiViewExecute(view, 0);
        while MsiViewFetch(view, &mut record) == 0 {
            let cells: Vec<_> = (1..=columns).map(|at| field(record, at)).collect();
            lines.push(cells.join("|"));
            MsiCloseHandle(record);
        }
        MsiCloseHandle(view);
    }
    lines
}

/// Makes a table with its rows. The columns are as in SQL, and the fields go separated by `|`: what
/// is a number is written as one.
fn table(database: &Handle, name: &str, columns: &str, rows: &[&str]) {
    let code = run(
        database,
        &format!("CREATE TABLE `{name}` ({columns})"),
        None,
    );
    assert_eq!(code, 0, "{name}");
    let names = columns.split(" PRIMARY").next().unwrap().split(", ");
    let names: Vec<_> = names.map(|one| one.split(' ').next().unwrap()).collect();
    for row in rows {
        let cells = row.split('|').zip(columns.split(", "));
        let (mut used, mut values) = (Vec::new(), Vec::new());
        for ((cell, column), name) in cells.zip(&names) {
            if cell.is_empty() {
                continue;
            }
            used.push(*name);
            values.push(match column.contains("CHAR") {
                true => format!("'{cell}'"),
                false => cell.into(),
            });
        }
        let (used, values) = (used.join(", "), values.join(", "));
        let text = format!("INSERT INTO `{name}` ({used}) VALUES ({values})");
        assert_eq!(run(database, &text, None), 0, "{text}");
    }
}

fn summary(database: &Handle, texts: &[(u32, &str)], numbers: &[(u32, i32)]) {
    const TEXT: u32 = 30;
    const NUMBER: u32 = 3;
    let mut handle = 0;
    // SAFETY: the texts end in a null.
    unsafe {
        MsiGetSummaryInformationW(database.0, null(), 20, &mut handle);
        for (id, text) in texts {
            MsiSummaryInfoSetPropertyW(handle, *id, TEXT, 0, null(), w!(text));
        }
        for (id, number) in numbers {
            MsiSummaryInfoSetPropertyW(handle, *id, NUMBER, *number, null(), null());
        }
        assert_eq!(MsiSummaryInfoPersist(handle), 0);
        MsiCloseHandle(handle);
    }
}

fn cabinet(path: &Path, files: &[(&str, &[u8])]) {
    let mut builder = cab::CabinetBuilder::new();
    let folder = builder.add_folder(cab::CompressionType::MsZip);
    for (name, _) in files {
        folder.add_file(*name);
    }
    let mut writer = builder.build(io::Cursor::new(Vec::new())).unwrap();
    while let Some(mut file) = writer.next_file().unwrap() {
        let name = file.file_name().to_string();
        let found = files.iter().find(|(other, _)| *other == name);
        file.write_all(found.unwrap().1).unwrap();
    }
    fs::write(path, writer.finish().unwrap().into_inner()).unwrap();
}

/// A package with two features, a DLL with its actions, and a component that is found by a name.
fn package(folder: &Path, fails: bool) -> PathBuf {
    let path = folder.join(if fails { "fails.msi" } else { "library.msi" });
    let p = &open(&path, CREATE);
    table(
        p,
        "Property",
        "Property CHAR(72) NOT NULL, Value LONGCHAR NOT NULL LOCALIZABLE PRIMARY KEY Property",
        &[
            &format!("ProductCode|{PRODUCT}"),
            "ProductVersion|1.0.0",
            &format!("UpgradeCode|{FAMILY}"),
            "ProductName|Library test",
            "ProductLanguage|1033",
            "Manufacturer|windrost",
            "ALLUSERS|2",
            "MSIINSTALLPERUSER|1",
            r#"Quiet|"C:\Windows\SysWOW64\cmd.exe" /c echo quiet> C:\Users\usuario\quiet.txt"#,
        ],
    );
    table(
        p,
        "Directory",
        "Directory CHAR(72) NOT NULL, Directory_Parent CHAR(72), \
         DefaultDir CHAR(255) NOT NULL LOCALIZABLE PRIMARY KEY Directory",
        &[
            "TARGETDIR||SourceDir",
            "ProgramFiles64Folder|TARGETDIR|PFiles",
            "APPFOLDER|ProgramFiles64Folder|msi library",
        ],
    );
    table(
        p,
        "Component",
        "Component CHAR(72) NOT NULL, ComponentId CHAR(38), Directory_ CHAR(72) NOT NULL, \
         Attributes SHORT NOT NULL, Condition CHAR(255), KeyPath CHAR(72) PRIMARY KEY Component",
        &[
            &format!("Main|{MAIN}|APPFOLDER|256||main"),
            &format!("Extra|{EXTRA}|APPFOLDER|256||extra"),
        ],
    );
    table(
        p,
        "Feature",
        "Feature CHAR(38) NOT NULL, Feature_Parent CHAR(38), Title CHAR(64) LOCALIZABLE, \
         Description CHAR(255) LOCALIZABLE, Display SHORT, Level SHORT NOT NULL, \
         Directory_ CHAR(72), Attributes SHORT NOT NULL PRIMARY KEY Feature",
        &["Main||The main one||1|1||0", "Extra|Main|More||2|1||0"],
    );
    table(
        p,
        "FeatureComponents",
        "Feature_ CHAR(38) NOT NULL, Component_ CHAR(72) NOT NULL \
         PRIMARY KEY Feature_, Component_",
        &["Main|Main", "Extra|Extra"],
    );
    table(
        p,
        "File",
        "File CHAR(72) NOT NULL, Component_ CHAR(72) NOT NULL, \
         FileName CHAR(255) NOT NULL LOCALIZABLE, FileSize LONG NOT NULL, Version CHAR(72), \
         Language CHAR(20), Attributes SHORT, Sequence SHORT NOT NULL PRIMARY KEY File",
        &[
            "main|Main|main.txt|5000||||1",
            "extra|Extra|extra.txt|5||||2",
        ],
    );
    table(
        p,
        "Media",
        "DiskId SHORT NOT NULL, LastSequence SHORT NOT NULL, DiskPrompt CHAR(64) LOCALIZABLE, \
         Cabinet CHAR(255), VolumeLabel CHAR(32), Source CHAR(72) PRIMARY KEY DiskId",
        &["1|2||#inside||"],
    );
    table(
        p,
        "Registry",
        "Registry CHAR(72) NOT NULL, Root SHORT NOT NULL, Key CHAR(255) NOT NULL LOCALIZABLE, \
         Name CHAR(255) LOCALIZABLE, Value LONGCHAR LOCALIZABLE, \
         Component_ CHAR(72) NOT NULL PRIMARY KEY Registry",
        &[r"r1|1|Software\windrost-msi-library|extra|[ProductName]|Extra"],
    );
    table(
        p,
        "PublishComponent",
        "ComponentId CHAR(38) NOT NULL, Qualifier CHAR(255) NOT NULL, \
         Component_ CHAR(72) NOT NULL, AppData CHAR(255) LOCALIZABLE, \
         Feature_ CHAR(38) NOT NULL PRIMARY KEY ComponentId, Qualifier, Component_, Feature_",
        &[&format!("{CATEGORY}|english|Main|The text|Main")],
    );
    table(
        p,
        "Binary",
        "Name CHAR(72) NOT NULL, Data OBJECT NOT NULL PRIMARY KEY Name",
        &[],
    );
    table(
        p,
        "CustomAction",
        "Action CHAR(72) NOT NULL, Type SHORT NOT NULL, Source CHAR(72), Target CHAR(255) \
         PRIMARY KEY Action",
        &[
            "Decide|1|library|Decide",
            "Undo|1281|library|Undo",
            "Write|1025|library|Write",
            "Finish|1537|library|Finish",
            "Fail|1025|library|Fail",
            "Leave|1|library|Leave",
            "Quiet|1025|old|WixQuietExec",
        ],
    );
    let mut steps = vec![
        "AppSearch||5",
        "LaunchConditions||6",
        "FindRelatedProducts||4",
        "CostInitialize||10",
        "FileCost||11",
        "CostFinalize||12",
        "Decide|NOT Installed|13",
        "InstallValidate||20",
        "InstallInitialize||21",
        "Leave|REMOVE=\"ALL\"|25",
        "RemoveFiles||30",
        "InstallFiles||40",
        "WriteRegistryValues||41",
        "Undo|DECIDED AND NOT Installed|42",
        "Write|DECIDED AND NOT Installed|43",
        "Finish|NOT Installed|44",
        "Quiet|NOT Installed|46",
        "InstallFinalize||90",
    ];
    if fails {
        steps.push("Fail|NOT Installed|45");
    }
    table(
        p,
        "InstallExecuteSequence",
        "Action CHAR(72) NOT NULL, Condition CHAR(255), Sequence SHORT PRIMARY KEY Action",
        &steps,
    );
    // What many look for, to know which Windows it is.
    table(
        p,
        "AppSearch",
        "Property CHAR(72) NOT NULL, Signature_ CHAR(72) NOT NULL PRIMARY KEY Property, Signature_",
        &["FOUND|ten", "TOONEW|new", "BUILD|build"],
    );
    table(
        p,
        "Signature",
        "Signature CHAR(72) NOT NULL, FileName CHAR(255) NOT NULL, MinVersion CHAR(20), \
         MaxVersion CHAR(20) PRIMARY KEY Signature",
        &[
            "ten|advapi32.dll|6.3.10000.0|",
            "new|advapi32.dll|99.0.0.0|",
        ],
    );
    table(
        p,
        "DrLocator",
        "Signature_ CHAR(72) NOT NULL, Parent CHAR(72), Path CHAR(255), Depth SHORT \
         PRIMARY KEY Signature_, Parent, Path",
        &["ten||[SystemFolder]|0", "new||[SystemFolder]|0"],
    );
    // In the view for 32 bits, which on Windows has the same there.
    table(
        p,
        "RegLocator",
        "Signature_ CHAR(72) NOT NULL, Root SHORT NOT NULL, Key CHAR(255) NOT NULL, \
         Name CHAR(255), Type SHORT PRIMARY KEY Signature_",
        &[r"build|2|SOFTWARE\Microsoft\Windows NT\CurrentVersion|CurrentBuildNumber|2"],
    );
    // windrost already has Visual C++, but not one that new.
    table(
        p,
        "Upgrade",
        "UpgradeCode CHAR(38) NOT NULL, VersionMin CHAR(20), VersionMax CHAR(20), \
         Language CHAR(255), Attributes LONG NOT NULL, Remove CHAR(255), \
         ActionProperty CHAR(72) NOT NULL \
         PRIMARY KEY UpgradeCode, VersionMin, VersionMax, Language, Attributes",
        &[
            "{36F68A90-239C-34DF-B58C-64B30153CE35}|14.52.37025|||258||VISUALC",
            "{36F68A90-239C-34DF-B58C-64B30153CE35}|15.0.0|||258||NEWVISUALC",
        ],
    );
    table(
        p,
        "LaunchCondition",
        "Condition CHAR(255) NOT NULL, Description CHAR(255) NOT NULL LOCALIZABLE \
         PRIMARY KEY Condition",
        &["FOUND AND NOT TOONEW AND BUILD >= 19045 AND VISUALC AND NOT NEWVISUALC|Another Windows"],
    );
    table(
        p,
        "Dialog",
        "Dialog CHAR(72) NOT NULL, HCentering SHORT NOT NULL, VCentering SHORT NOT NULL, \
         Width SHORT NOT NULL, Height SHORT NOT NULL, Attributes LONG, Title CHAR(128) LOCALIZABLE, \
         Control_First CHAR(50) PRIMARY KEY Dialog",
        &["Hello|50|50|200|100|3|About [ProductName]|Close"],
    );
    table(
        p,
        "Control",
        "Dialog_ CHAR(72) NOT NULL, Control CHAR(50) NOT NULL, Type CHAR(20) NOT NULL, \
         X SHORT NOT NULL, Y SHORT NOT NULL, Width SHORT NOT NULL, Height SHORT NOT NULL, \
         Attributes LONG, Text LONGCHAR LOCALIZABLE PRIMARY KEY Dialog_, Control",
        &["Hello|Close|PushButton|10|70|56|17|3|Close"],
    );
    summary(
        p,
        &[(2, "Installation"), (7, "x64;1033"), (9, PACKAGE)],
        &[(14, 500), (15, 2)],
    );
    let inside = folder.join("inside.cab");
    cabinet(&inside, &[("main", &[b'1'; 5000]), ("extra", b"extra")]);
    let text = "INSERT INTO `_Streams` (`Name`, `Data`) VALUES ('inside', ?)";
    check("the cabinet goes in", run(p, text, Some(&inside)), 0);
    let text = "INSERT INTO `Binary` (`Name`, `Data`) VALUES ('library', ?)";
    let library = Path::new(r"C:\Pruebas\msi_action.dll");
    check("and the DLL", run(p, text, Some(library)), 0);
    // Enough to see that it is a library for 32 bits: it is never loaded.
    let old = folder.join("old.dll");
    let header = [&[0; 0x3C][..], &[0x40, 0, 0, 0], b"PE\0\0\x4C\x01"].concat();
    fs::write(&old, header).unwrap();
    let text = "INSERT INTO `Binary` (`Name`, `Data`) VALUES ('old', ?)";
    check("and one for 32 bits", run(p, text, Some(&old)), 0);
    // SAFETY: it is a number.
    check("it is saved", unsafe { MsiDatabaseCommit(p.0) }, 0);
    path
}

/// The version 1.0.1, which changes a file and brings it in the patch.
fn patch(folder: &Path, package: &Path) -> PathBuf {
    const CHECK_PRODUCT: i32 = 2;
    const CHECK_ALL_EQUAL: i32 = 0x20 | 0x100;
    let (second, third) = (folder.join("second.msi"), folder.join("third.msi"));
    let changes = [
        "UPDATE `Property` SET `Value`='1.0.1' WHERE `Property`='ProductVersion'",
        "UPDATE `File` SET `Sequence`=10, `FileSize`=3 WHERE `File`='main'",
    ];
    let about =
        ["INSERT INTO `Media` (`DiskId`, `LastSequence`, `Cabinet`) VALUES (2, 10, '#patched')"];
    let make = |from: &Path, to: &Path, changes: &[&str]| {
        fs::copy(from, to).unwrap();
        let p = open(to, 1);
        for text in changes {
            assert_eq!(run(&p, text, None), 0, "{text}");
        }
        // SAFETY: it is a number.
        unsafe { MsiDatabaseCommit(p.0) };
    };
    make(package, &second, &changes);
    make(&second, &third, &about);
    let transform = |new: &Path, old: &Path, name: &str| {
        let path = folder.join(name);
        let (new, old) = (open(new, READ), open(old, READ));
        let checks = CHECK_PRODUCT | CHECK_ALL_EQUAL;
        // SAFETY: the texts end in a null.
        unsafe {
            let to = wide(path.to_str().unwrap());
            let made = MsiDatabaseGenerateTransformW(new.0, old.0, to.as_ptr(), 0, 0);
            check("a transform is made", made, 0);
            let said = MsiCreateTransformSummaryInfoW(new.0, old.0, to.as_ptr(), 0, checks);
            check("with its summary", said, 0);
        }
        path
    };
    let first = transform(&second, package, "first.mst");
    let other = transform(&third, &second, "other.mst");
    // It gives the same.
    let copy = folder.join("copy.msi");
    fs::copy(package, &copy).unwrap();
    {
        let p = open(&copy, 1);
        // SAFETY: the texts end in a null.
        let code = unsafe { MsiDatabaseApplyTransformW(p.0, w!(first.to_str().unwrap()), 0) };
        check("it can be applied", code, 0);
        let text = "SELECT `Value` FROM `Property` WHERE `Property`='ProductVersion'";
        check(
            "and it changes it",
            query(&p, text, 1),
            vec!["1.0.1".into()],
        );
    }

    let path = folder.join("patch.msp");
    let p = &open(&path, CREATE | PATCH_FILE);
    for (name, file) in [("T1", &first), ("#T1", &other)] {
        let text = format!("INSERT INTO `_Storages` (`Name`, `Data`) VALUES ('{name}', ?)");
        check(
            "a transform goes in the patch",
            run(p, &text, Some(file)),
            0,
        );
    }
    let changed = folder.join("patched.cab");
    cabinet(&changed, &[("main", b"new")]);
    let text = "INSERT INTO `_Streams` (`Name`, `Data`) VALUES ('patched', ?)";
    check("and its cabinet", run(p, text, Some(&changed)), 0);
    table(
        p,
        "MsiPatchMetadata",
        "Company CHAR(72), Property CHAR(72) NOT NULL, Value LONGCHAR NOT NULL LOCALIZABLE \
         PRIMARY KEY Company, Property",
        &["|AllowRemoval|1", "|DisplayName|The first patch"],
    );
    summary(p, &[(7, PRODUCT), (8, ":T1;:#T1"), (9, PATCH)], &[(15, 1)]);
    // SAFETY: it is a number.
    check("the patch is saved", unsafe { MsiDatabaseCommit(p.0) }, 0);
    path
}

// --- What is tested ---

fn databases(folder: &Path, package: &Path) {
    println!("databases:");
    let p = open(package, READ);
    let text = "SELECT `File`, `FileName`, `Component`.`ComponentId` FROM `File`, `Component` \
                WHERE `File`.`Component_` = `Component`.`Component` AND `Sequence` > 1";
    check(
        "a join",
        query(&p, text, 3),
        vec![format!("extra|extra.txt|{EXTRA}")],
    );
    check("a wrong query", run(&p, "SELECT FROM WHERE", None), 1615);
    let (mut record, mut view) = (0, 0);
    // SAFETY: the texts end in a null, and the places are from here.
    unsafe {
        MsiDatabaseGetPrimaryKeysW(p.0, w!("FeatureComponents"), &mut record);
        let keys = (field(record, 0), field(record, 1), field(record, 2));
        let expected = ("FeatureComponents", "Feature_", "Component_");
        check(
            "the keys",
            keys,
            (expected.0.into(), expected.1.into(), expected.2.into()),
        );
        check(
            "one that is saved",
            MsiDatabaseIsTablePersistentW(p.0, w!("File")),
            1,
        );
        check(
            "one that is not there",
            MsiDatabaseIsTablePersistentW(p.0, w!("No")),
            2,
        );
        MsiDatabaseOpenViewW(p.0, w!("SELECT `File`, `FileSize` FROM `File`"), &mut view);
        MsiViewExecute(view, 0);
        MsiViewGetColumnInfo(view, 1, &mut record);
        check(
            "the types",
            (field(record, 1), field(record, 2)),
            ("s72".into(), "i4".into()),
        );
        let folder = wide(folder.to_str().unwrap());
        let file = wide("feature.idt");
        let code = MsiDatabaseExportW(p.0, w!("Feature"), folder.as_ptr(), file.as_ptr());
        check("a table is exported", code, 0);
        let mut other = 0;
        MsiOpenDatabaseW(w!(""), CREATE as _, &mut other);
        let other = Handle(other);
        let code = MsiDatabaseImportW(other.0, folder.as_ptr(), file.as_ptr());
        check("and imported", code, 0);
        let text = "SELECT `Feature`, `Feature_Parent`, `Title` FROM `Feature` ORDER BY `Title`";
        let expected = vec!["Extra|Main|More".to_string(), "Main||The main one".into()];
        check("as it was", query(&other, text, 3), expected);
        MsiCloseAllHandles();
    }
}

fn session(package: &Path) {
    println!("a package that is only looked at:");
    let mut handle = 0;
    // SAFETY: the texts end in a null, and the places are from here.
    unsafe {
        let path = wide(package.to_str().unwrap());
        check(
            "it opens",
            MsiOpenPackageExW(path.as_ptr(), 1, &mut handle),
            0,
        );
        let (mut now, mut then) = (0, 0);
        let (main, extra) = (wide("Main"), wide("Extra"));
        let code = MsiGetFeatureStateW(handle, main.as_ptr(), &mut now, &mut then);
        check("without the costs there are no states", code, 1626);
        for action in ["CostInitialize", "FileCost", "CostFinalize"] {
            check(action, MsiDoActionW(handle, w!(action)), 0);
        }
        MsiGetFeatureStateW(handle, extra.as_ptr(), &mut now, &mut then);
        check("it would be installed", (now, then), (ABSENT, LOCAL));
        let mut cost = 0;
        MsiGetFeatureCostW(handle, main.as_ptr(), 1, LOCAL, &mut cost);
        check("what both take up", cost, 24);
        let mut states = 0;
        MsiGetFeatureValidStatesW(handle, main.as_ptr(), &mut states);
        check("how it can be", states, 1 << ABSENT | 1 << LOCAL);
        check(
            "it is left out",
            MsiSetFeatureStateW(handle, main.as_ptr(), ABSENT),
            0,
        );
        MsiGetFeatureStateW(handle, extra.as_ptr(), &mut now, &mut then);
        check("and with it the one inside", (now, then), (ABSENT, UNKNOWN));
        MsiSetFeatureStateW(handle, extra.as_ptr(), LOCAL);
        MsiGetFeatureStateW(handle, main.as_ptr(), &mut now, &mut then);
        check(
            "asking for that one brings the other",
            (now, then),
            (ABSENT, LOCAL),
        );
        MsiSetFeatureStateW(handle, main.as_ptr(), ABSENT);
        MsiSetPropertyW(handle, w!("Mine"), w!("value"));
        let text = ask(|text, size| MsiGetPropertyW(handle, w!("Mine"), text, size));
        check("a property", text, (0, "value".into()));
        let conditions = ["Mine = \"value\" AND NOT Installed", "&Main = 3", "", "1 1"];
        let found = conditions.map(|text| MsiEvaluateConditionW(handle, w!(text)));
        check("the conditions", found, [1, 0, 2, 3]);
        check("there is room", MsiVerifyDiskSpace(handle), 0);
        MsiCloseHandle(handle);
    }
}

static HEARD: Mutex<Vec<String>> = Mutex::new(Vec::new());

unsafe extern "system" fn listen(_: usize, kind: u32, text: *const u16) -> i32 {
    // SAFETY: it ends in a null.
    let text = unsafe {
        let size = (0..).take_while(|&at| *text.add(at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, size))
    };
    HEARD
        .lock()
        .unwrap()
        .push(format!("{:x} {text}", kind >> 24));
    1
}

fn seen() -> Vec<String> {
    let text = fs::read_to_string(SEEN).unwrap_or_default();
    let _ = fs::remove_file(SEEN);
    text.lines().map(String::from).collect()
}

fn read(name: &str) -> Option<String> {
    fs::read_to_string(format!("{TARGET}{name}")).ok()
}

fn value() -> Option<String> {
    let key = registry::Path::parse(r"HKCU\Software\windrost-msi-library")?;
    let value = key.open(registry::READ).ok()?.value("extra").ok()?;
    Some(registry::until_null(&registry::units(&value.data)))
}

fn info(name: &str) -> (u32, String) {
    // SAFETY: the texts end in a null, and there is as much room as it says.
    ask(|text, size| unsafe { MsiGetProductInfoW(w!(PRODUCT), w!(name), text, size) })
}

fn install(package: &Path, line: &str) -> u32 {
    // SAFETY: the texts end in a null.
    unsafe { MsiInstallProductW(w!(package.to_str().unwrap()), w!(line)) }
}

fn product_state() -> i32 {
    // SAFETY: the text ends in a null.
    unsafe { MsiQueryProductStateW(w!(PRODUCT)) }
}

fn installing(package: &Path) {
    /// Everything that is asked for here.
    const WANTED: u32 = 1 << 4 | 1 << 8 | 1 << 0xA | 1 << 0x1A | 1 << 0x1B;
    println!("installing:");
    // SAFETY: the function lives as long as the program.
    unsafe { MsiSetExternalUIW(Some(listen), WANTED, 0) };
    check(
        "it is installed",
        install(package, "COMPANYNAME=\"The \"\"company\"\"\""),
        0,
    );
    // SAFETY: the same.
    unsafe { MsiSetExternalUIW(None, 0, 0) };
    let heard = std::mem::take(&mut *HEARD.lock().unwrap());
    let has = |text: &str| heard.iter().any(|one| one.starts_with(text));
    check(
        "the message of its DLL",
        has("4 from the DLL of Library test"),
        true,
    );
    check("the progress", has("a 1: 0 2: ") && has("a 1: 2 2: "), true);
    check("the steps", has("8 ") && has("1a ") && has("1b "), true);
    let expected = vec![
        format!("write files=2;path={TARGET};answer=1 name=[] scheduled=1 database=0"),
        "finish".into(),
    ];
    check("what its DLL saw", seen(), expected);
    let quiet = r"C:\Users\usuario\quiet.txt";
    let text = fs::read_to_string(quiet).unwrap_or_default();
    check("a command without its window", text.trim(), "quiet");
    let _ = fs::remove_file(quiet);
    check(
        "its files",
        read("main.txt").map(|text| text.len()),
        Some(5000),
    );
    check("the other", read("extra.txt"), Some("extra".into()));
    check("its value", value(), Some("Library test".into()));
}

fn asking() {
    println!("what is installed:");
    check("the product", product_state(), INSTALLED);
    for (name, expected) in [
        ("ProductName", "Library test"),
        ("VersionString", "1.0.0"),
        ("PackageCode", PACKAGE),
        ("PackageName", "library.msi"),
        ("AssignmentType", "0"),
    ] {
        check(name, info(name), (0, expected.into()));
    }
    check("one that does not exist", info("Nothing").0, 1608);
    let local = info("LocalPackage").1;
    check("its package is kept", Path::new(&local).is_file(), true);
    let product = wide(PRODUCT);
    let (main, extra) = (wide("Main"), wide("Extra"));
    // SAFETY: the texts end in a null, and the places are from here.
    unsafe {
        let product = product.as_ptr();
        let mut features = Vec::new();
        let (mut name, mut parent) = ([0; 39], [0; 39]);
        let (one, other) = (name.as_mut_ptr(), parent.as_mut_ptr());
        while MsiEnumFeaturesW(product, features.len() as u32, one, other) == 0 {
            features.push((letters(&name), letters(&parent)));
        }
        features.sort();
        let expected = vec![
            ("Extra".into(), "Main".into()),
            ("Main".into(), String::new()),
        ];
        check("its features", features, expected);
        check(
            "one of them",
            MsiQueryFeatureStateW(product, extra.as_ptr()),
            LOCAL,
        );
        let mut code = [0; 39];
        MsiEnumRelatedProductsW(w!(FAMILY), 0, 0, code.as_mut_ptr());
        check("by its family", letters(&code), PRODUCT.into());
        code = [0; 39];
        MsiEnumClientsW(w!(MAIN), 0, code.as_mut_ptr());
        check("by its component", letters(&code), PRODUCT.into());
        let path = format!("{TARGET}main.txt");
        let found = ask(|text, size| MsiGetComponentPathW(product, w!(MAIN), text, size) as u32);
        check("where a component is", found, (LOCAL as u32, path.clone()));
        let found = ask(|text, size| MsiLocateComponentW(w!(MAIN), text, size) as u32);
        check("without the product", found, (LOCAL as u32, path.clone()));
        let found = ask(|text, size| {
            MsiProvideQualifiedComponentW(w!(CATEGORY), w!("english"), 0, text, size)
        });
        check("by its name", found, (0, path.clone()));
        let (mut count, mut day) = (0, 0);
        let before = MsiGetFeatureUsageW(product, main.as_ptr(), &mut count, &mut day);
        let first = count;
        MsiUseFeatureW(product, main.as_ptr());
        MsiGetFeatureUsageW(product, main.as_ptr(), &mut count, &mut day);
        check(
            "the use of a feature",
            (before, count - first, day != 0),
            (0, 1, true),
        );
        let mut user = [[0; 64]; 3];
        let [mut a, mut b, mut c] = [64; 3];
        let [one, two, three] = &mut user;
        let (one, two, three) = (one.as_mut_ptr(), two.as_mut_ptr(), three.as_mut_ptr());
        let code = MsiGetUserInfoW(product, one, &mut a, two, &mut b, three, &mut c);
        check(
            "who uses it",
            (code, letters(&user[1])),
            (1, "The \"company\"".into()),
        );
        sources(product);
        let mut handle = 0;
        check("it is opened", MsiOpenProductW(product, &mut handle), 0);
        let found = MsiEvaluateConditionW(handle, w!("Installed"));
        check("and it is known that it is there", found, 1);
        MsiCloseHandle(handle);

        // Something that is missing is put back.
        fs::remove_file(&path).unwrap();
        let found = ask(|text, size| {
            MsiProvideComponentW(product, main.as_ptr(), w!(MAIN), u32::MAX, text, size)
        });
        check("without installing it, it is missing", found.0, 2);
        let found =
            ask(|text, size| MsiProvideComponentW(product, main.as_ptr(), w!(MAIN), 0, text, size));
        check(
            "it is installed again",
            (found.0, Path::new(&path).is_file()),
            (0, true),
        );
        fs::remove_file(&path).unwrap();
        check("and all of it", MsiReinstallProductW(product, 2), 0);
        check("is there", Path::new(&path).is_file(), true);
    }
}

unsafe fn sources(product: *const u16) {
    const NETWORK: u32 = 1;
    // SAFETY: the caller guarantees the text, and the rest are from here.
    unsafe {
        let code = MsiSourceListAddSourceExW(product, null(), USER, NETWORK, w!(r"\\a\b"), 1);
        check("another source", code, 0);
        let source = |index| {
            let (code, text) = ask(|text, size| {
                MsiSourceListEnumSourcesW(product, null(), USER, NETWORK, index, text, size)
            });
            (code, text.ends_with('\\'))
        };
        let first = ask(|text, size| {
            MsiSourceListEnumSourcesW(product, null(), USER, NETWORK, 0, text, size)
        });
        check("goes first", first, (0, r"\\a\b\".into()));
        check(
            "and there are two",
            (source(1), source(2).0),
            ((0, true), 259),
        );
        let found = ask(|text, size| {
            let name = wide("LastUsedType");
            MsiSourceListGetInfoW(product, null(), USER, 0, name.as_ptr(), text, size)
        });
        check("of which kind was the last", found, (0, "n".into()));
    }
}

fn features() {
    println!("features:");
    let (product, extra) = (wide(PRODUCT), wide("Extra"));
    let (product, extra) = (product.as_ptr(), extra.as_ptr());
    // SAFETY: the texts end in a null.
    unsafe {
        check(
            "one is removed",
            MsiConfigureFeatureW(product, extra, ABSENT),
            0,
        );
        check(
            "it is not there",
            MsiQueryFeatureStateW(product, extra),
            ABSENT,
        );
        check("nor its file", read("extra.txt"), None);
        check("nor its value", value(), None);
        check("the rest is", read("main.txt").is_some(), true);
        check(
            "it is put back",
            MsiConfigureFeatureW(product, extra, LOCAL),
            0,
        );
        check("it is there", MsiQueryFeatureStateW(product, extra), LOCAL);
        check("and its file", read("extra.txt"), Some("extra".into()));
    }
}

fn patching(package: &Path, patch: &Path) {
    println!("patches:");
    let path = wide(patch.to_str().unwrap());
    let product = wide(PRODUCT);
    let (path, product) = (path.as_ptr(), product.as_ptr());
    // SAFETY: the texts end in a null, and the places are from here.
    unsafe {
        let (_, xml) = ask(|text, size| MsiExtractPatchXMLDataW(path, 0, text, size));
        check(
            "what it is for",
            xml.contains(PRODUCT) && xml.contains(">1.0.0<"),
            true,
        );
        let xml = wide(&xml);
        let of = |data, kind| PatchInfo {
            data,
            kind,
            order: 9,
            status: 9,
        };
        let mut all = [of(path, 0), of(xml.as_ptr(), 2)];
        let main = wide(package.to_str().unwrap());
        let code = MsiDetermineApplicablePatchesW(main.as_ptr(), 2, all.as_mut_ptr());
        let found = all.map(|one| (one.order, one.status));
        check("it can be applied", (code, found), (0, [(0, 0), (1, 0)]));
        let (mut count, mut records) = (0, null_mut());
        let code = MsiGetPatchFileListW(product, path, &mut count, &mut records);
        check("the files that it changes", (code, count), (0, 1));
        if count == 1 {
            check("which one", field(*records, 0), format!("{TARGET}main.txt"));
        }
        check("it is applied", MsiApplyPatchW(path, null(), 0, null()), 0);
        check("the new file", read("main.txt"), Some("new".into()));
        check(
            "the other one stays",
            read("extra.txt"),
            Some("extra".into()),
        );
        check("the new version", info("VersionString").1, "1.0.1".into());
        let mut code = [0; 39];
        let (none, no_context, size) = (null_mut(), null_mut(), null_mut());
        let (one, no_sid) = (code.as_mut_ptr(), null());
        let list = || {
            MsiEnumPatchesExW(
                product, no_sid, ALL, 1, 0, one, none, no_context, none, size,
            )
        };
        check("it is in the list", list(), 0);
        check("with its code", letters(&code), PATCH.into());
        check(
            "it stays with the rest",
            MsiReinstallProductW(product, 2),
            0,
        );
        check(
            "the new file is still there",
            read("main.txt"),
            Some("new".into()),
        );
        let code = MsiRemovePatchesW(w!(PATCH), product, 2, null());
        check("it is removed", code, 0);
        check(
            "the old file",
            read("main.txt").map(|text| text.len()),
            Some(5000),
        );
        check("the old version", info("VersionString").1, "1.0.0".into());
    }
}

fn files() {
    println!("files:");
    let path = r"C:\Users\usuario\hash.txt";
    fs::write(path, "abc").unwrap();
    let mut hash = [20, 0, 0, 0, 0];
    // SAFETY: the texts end in a null, and the places are from here.
    unsafe {
        check("a hash", MsiGetFileHashW(w!(path), 0, &mut hash), 0);
        // That of «abc», which is in the RFC 1321.
        let expected = [20, 0x9850_0190, 0xb04f_d23c, 0x7d3f_96d6, 0x727f_e128];
        check("is the one of MD5", hash, expected);
        let (zero, size) = (null_mut(), null_mut());
        let version =
            |path: &str| ask(|text, room| MsiGetFileVersionW(w!(path), text, room, zero, size)).0;
        check("without a version", version(path), 1006);
        check("that is not there", version(r"C:\nothing"), 2);
        check("with a version", version(r"C:\Pruebas\extras.exe"), 0);
    }
    fs::remove_file(path).unwrap();
}

fn preview(package: &Path) {
    println!("preview:");
    let (database, mut handle) = (open(package, READ), 0);
    // SAFETY: the texts end in a null, and the place is from here.
    unsafe {
        check("it starts", MsiEnableUIPreview(database.0, &mut handle), 0);
        check("a dialog", MsiPreviewDialogW(handle, w!("Hello")), 0);
        let window = FindWindowW(null(), w!("About Library test"));
        check("is shown", window != 0, true);
        check(
            "one that is not there",
            MsiPreviewDialogW(handle, w!("No")),
            1627,
        );
        MsiCloseHandle(handle);
    }
}

fn removing(package: &Path) {
    println!("removing:");
    // SAFETY: the text ends in a null.
    let code = unsafe { MsiConfigureProductW(w!(PRODUCT), 0, ABSENT) };
    check("it is removed", code, 0);
    check(
        "what its DLL saw",
        seen(),
        vec![format!("leave remove=ALL folder={TARGET}")],
    );
    check("nothing is left", Path::new(TARGET).exists(), false);
    check("it is not installed", product_state(), UNKNOWN);
    let mut code = [0; 39];
    // SAFETY: the texts end in a null, and the place is from here.
    unsafe {
        let found = MsiEnumClientsW(w!(MAIN), 0, code.as_mut_ptr());
        check("nor its component", found, 1607);
    }

    println!("several as one:");
    let (mut handle, mut event) = (0, 0);
    // SAFETY: the texts end in a null, and the places are from here.
    unsafe {
        let begin = MsiBeginTransactionW(w!("Test"), 0, &mut handle, &mut event);
        check("it begins", begin, 0);
        check(
            "only once",
            MsiBeginTransactionW(w!("Other"), 0, &mut handle, &mut event),
            1618,
        );
        check("one is installed", install(package, "ADDLOCAL=Main"), 0);
        check("only what is asked for", read("extra.txt"), None);
        check("it is abandoned", MsiEndTransaction(0), 0);
        check("and it is not there", product_state(), UNKNOWN);
    }
    seen();
}

fn failing(package: &Path) {
    println!("one that fails:");
    check("it fails", install(package, ""), 1603);
    let seen = seen();
    let seen: Vec<&str> = seen.iter().skip(1).map(String::as_str).collect();
    check("and it is undone", seen, vec!["fail", "undo"]);
    check("nothing is left", Path::new(TARGET).exists(), false);
    check("it is not installed", product_state(), UNKNOWN);
}

fn main() {
    if !registry::has_authors() {
        println!("only on windrost: it writes in the registry");
        return;
    }
    const NO_WINDOWS: i32 = 2;
    // SAFETY: it carries no pointers.
    unsafe { MsiSetInternalUI(NO_WINDOWS, null_mut()) };
    let folder = PathBuf::from(r"C:\Users\usuario\msi library");
    let _ = fs::remove_dir_all(&folder);
    let _ = fs::remove_file(SEEN);
    fs::create_dir_all(&folder).unwrap();
    println!("making them:");
    let (good, bad) = (package(&folder, false), package(&folder, true));
    let patch = patch(&folder, &good);
    databases(&folder, &good);
    session(&good);
    installing(&good);
    asking();
    features();
    patching(&good, &patch);
    files();
    preview(&good);
    removing(&good);
    failing(&bad);
    let _ = fs::remove_dir_all(&folder);
    println!("msi library: {} wrong", FAILURES.load(Relaxed));
}
