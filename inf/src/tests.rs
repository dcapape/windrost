use super::*;

const SYSTEM: System = System {
    major: 10,
    minor: 0,
    build: 19045,
};

const SAMPLE: &str = r#"; A comment
[Version]
Signature = "$WINDOWS NT$"
Class = Sample ; another
ClassGuid = {78A1C341-4539-11D3-B88D-00C04FAD5171}
Provider = %Maker%
DriverVer = 12/31/2026,1.2.3.4
CatalogFile = sample.cat

[Manufacturer]
%Maker% = Devices, NTx86, NTamd64, NTamd64.10.0...16299, NTamd64.10.0...99999

[Devices.NTx86]
"Old" = Install, PCI\VEN_1
[Devices.NTamd64]
"Before" = Install, PCI\VEN_1234&DEV_11E8
[Devices.NTamd64.10.0...16299]
%Name% = Install, PCI\VEN_1234&DEV_11E8, \
    PCI\CC_00FF ; goes on
"Other ""one""" = Other, PCI\VEN_1234&DEV_0001
[Devices.NTamd64.10.0...99999]
"Later" = Install, PCI\VEN_1234&DEV_11E8

[Install]
CopyFiles = Nothing
[Install.NT]
CopyFiles = Files, @read.txt
AddReg = Settings
[install.ntamd64.services]
AddService = Sample, 0x00000002, Service

[Files]
sample.sys,, ,0x100
new.dat, old.dat

[DestinationDirs]
DefaultDestDir = 12
Files = 13
[SourceDisksNames]
1 = %Disk%,,, \files
[SourceDisksFiles]
sample.sys = 1, x64
old.dat = 1
read.txt = 1

[Settings]
HKR,, Text,, "with, comma "
HKR, Inside\, Number, 0x00010001, 0x10
HKR,, Bytes, 1, 01,ff
HKR,, List, 0x00010002, one, two
HKLM, Software\Sample, , 0x10
HKR,, Expanded, 0x00020000, %%SystemRoot%%\x

[Service]
DisplayName = %Name%
ServiceType = 1
StartType = 3
ErrorControl = 1
ServiceBinary = %13%\sample.sys

[Strings]
Maker = "The maker"
Name = "A device"
Disk = "Disk"
[Strings.0C0A]
Name = "Un dispositivo"
"#;

#[test]
fn versions_and_texts() {
    let inf = Inf::read(SAMPLE.as_bytes(), 0x0409);
    assert!(inf.is_of_nt());
    assert_eq!(inf.class(), "Sample");
    assert_eq!(inf.provider(), "The maker");
    assert_eq!(inf.version(), ("12/31/2026", "1.2.3.4"));
    let wide: Vec<u8> = [0xFEFF]
        .into_iter()
        .chain(SAMPLE.replace('\n', "\r\n").encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    // From Mexico: the Spanish of Spain will do.
    let inf = Inf::read(&wide, 0x080A);
    assert_eq!(inf.models(SYSTEM)[0].description, "Un dispositivo");
    assert_eq!(inf.models(SYSTEM)[0].maker, "The maker");
}

#[test]
fn models() {
    let inf = Inf::read(SAMPLE.as_bytes(), 0x0409);
    let models = inf.models(SYSTEM);
    assert_eq!(models.len(), 2);
    assert_eq!(models[0].description, "A device");
    assert_eq!(models[0].ids, [r"PCI\VEN_1234&DEV_11E8", r"PCI\CC_00FF"]);
    assert_eq!(models[1].description, r#"Other "one""#);
    let list = |ids: &[&str]| -> Vec<String> { ids.iter().map(|&id| id.into()).collect() };
    let rank = |hardware: &[&str], compatible: &[&str]| {
        let best = inf.best(&list(hardware), &list(compatible), SYSTEM);
        best.map(|(rank, model, _)| (rank, model.section))
    };
    let install = |rank| Some((rank, String::from("Install")));
    assert_eq!(rank(&["x", r"pci\ven_1234&dev_11e8"], &[]), install(1));
    assert_eq!(rank(&["x"], &[r"PCI\VEN_1234&DEV_11E8"]), install(0x2000));
    assert_eq!(rank(&["x"], &[r"PCI\CC_00FF"]), install(0x3100));
    assert_eq!(rank(&["x"], &["y"]), None);
}

#[test]
fn installing() {
    let inf = Inf::read(SAMPLE.as_bytes(), 0x0409);
    let section = inf.decorated("install", SYSTEM).unwrap();
    assert_eq!(section, "Install.NT");
    let copies = inf.copies(section);
    let copy = |source: &str, name: &str, folder| Copy {
        source: source.into(),
        name: name.into(),
        folder,
        inside: String::new(),
    };
    assert_eq!(
        copies,
        [
            copy(r"files\x64\sample.sys", "sample.sys", 13),
            copy(r"files\old.dat", "new.dat", 13),
            copy(r"files\read.txt", "read.txt", 12),
        ]
    );
    assert_eq!(inf.files().len(), 4);
    let service = &inf.services("Install.NTamd64.Services")[0];
    assert!(service.is_own);
    assert_eq!((&service.shown[..], service.start), ("A device", 3));
    let mut inf = inf;
    inf.put_folders(|number| (number == 13).then(|| String::from(r"C:\Store\")));
    let service = &inf.services("Install.NTamd64.Services")[0];
    assert_eq!(service.binary, r"C:\Store\sample.sys");
}

#[test]
fn registry() {
    let inf = Inf::read(SAMPLE.as_bytes(), 0x0409);
    let changes = inf.changes("Install.NT");
    let set = |kind, data: &[u8], when| Action::Set {
        kind,
        data: data.into(),
        when,
    };
    let always = When::Always;
    assert_eq!(
        changes[0].action,
        set(1, &wide(&["with, comma "], false), always)
    );
    assert_eq!(
        (&changes[1].key[..], changes[1].root),
        ("Inside", Root::Own)
    );
    assert_eq!(changes[1].action, set(4, &[0x10, 0, 0, 0], always));
    assert_eq!(changes[2].action, set(3, &[1, 0xFF], always));
    let list = wide(&["one", "two"], true);
    assert_eq!(changes[3].action, set(7, &list, When::IfAbsent));
    assert_eq!(
        (changes[4].root, &changes[4].action),
        (Root::Machine, &Action::Create)
    );
    let text = wide(&[r"%SystemRoot%\x"], false);
    assert_eq!(changes[5].action, set(2, &text, always));
}

/// Those that only want what is in a file of Windows.
#[test]
fn winusb() {
    let text = "[Usb.NT.Services]\nInclude = winusb.inf\nNeeds = WINUSB.NT.Services\n\
                [Own.Services]\nAddService = WinUSB, 2, Own.Service\nNeeds = winusb.nt.services\n\
                [Own.Service]\nServiceBinary = WinUSB.sys\n\
                [Other.Services]\nNeeds = MODEM.NT.Services\n";
    let inf = Inf::read(text.as_bytes(), 0x0409);
    let names = |section: &str| {
        let all = inf.services(section).into_iter();
        all.map(|one| (one.name, one.is_own, one.binary))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names("Usb.NT.Services"),
        [("WinUSB".into(), true, String::new())]
    );
    assert_eq!(
        names("Own.Services"),
        [("WinUSB".into(), true, "WinUSB.sys".into())]
    );
    assert_eq!(names("Other.Services"), []);
}

#[test]
fn a_catalogue() {
    use crate::catalogue::{Found, entries_of, find, read, write};
    let inf = Inf::read(
        include_bytes!("../../ejemplos/edu_driver/edu_driver.inf"),
        0x409,
    );
    let own = entries_of(
        &inf,
        SYSTEM,
        1234,
        [0xA5; 32],
        "https://example.com/edu.zip",
        "0.2.0",
    );
    assert!(own.iter().any(|one| one.id == r"PCI\VEN_1234&DEV_11E8"));
    assert_eq!(own[0].version, "1.2.3.4");
    assert_eq!(read(&write(&own)).as_ref(), Some(&own));

    let mut all = own.clone();
    for (id, date, version) in [
        (r"pci\ven_1234&dev_11e8", "01/01/2027", "1.0"),
        (r"PCI\VEN_1234&DEV_11E8", "01/01/2027", "1.0.0.10"),
        (r"PCI\VEN_1234&DEV_11E8", "12/31/2026", "9.0"),
        (r"PCI\VEN_1234&CC_00FF", "01/01/2028", "3.0"),
    ] {
        let mut one = own[0].clone();
        (one.id, one.date, one.version) = (id.into(), date.into(), version.into());
        all.push(one);
    }
    let ids = [
        r"PCI\VEN_1234&DEV_11E8&REV_10",
        r"PCI\VEN_1234&DEV_11E8",
        r"PCI\VEN_1234&CC_00FF",
    ];
    let ids = ids.map(String::from);
    let version = |ids: &[String]| match find(&all, ids, "0.2.0") {
        Found::This(one) => Some(one.version.as_str()),
        _ => None,
    };
    assert_eq!(version(&ids), Some("1.0.0.10"));
    assert_eq!(version(&ids[2..]), Some("3.0"));
    assert_eq!(version(&ids[..1]), None);

    // The newest one does not work yet: first the other, and if there is none, it is said.
    let mut two = [own[0].clone(), own[0].clone()];
    two[0].id = ids[1].clone();
    (two[1].id, two[1].date, two[1].since) = (ids[1].clone(), "01/01/2030".into(), "0.10.0".into());
    assert_eq!(find(&two, &ids, "0.9.3"), Found::This(&two[0]));
    assert_eq!(find(&two, &ids, "0.10.0"), Found::This(&two[1]));
    assert_eq!(find(&two[1..], &ids, "0.9.3"), Found::Later(&two[1]));
    assert_eq!(find(&two, &ids[2..], "1.0.0"), Found::Nothing);
    // What is not right is left out, and what is after the version is for later ones.
    let good = two[0].write();
    for (from, to) in [
        ("0.2.0", "soon"),
        ("0.2.0", "2"),
        (" | 0.2.0", ""),
        ("1.2.3.4", "1.x"),
        ("/20", "/x"),
        ("| 1234 |", "| 0 |"),
        ("a5a5", "zzzz"),
    ] {
        let wrong = good.replace(from, to);
        assert_ne!(wrong, good);
        let text = format!("windrost-drivers 2\n{wrong}\n{good} | more\n");
        assert_eq!(read(&text).as_deref(), Some(&two[..1]), "{wrong}");
    }

    assert_eq!(read("<html>Not found</html>"), None);
    assert_eq!(read("windrost-drivers 1\n"), None);
    let strange = "windrost-drivers 2\r\n# nothing\r\nPCI\\X | 1 | 2 | 3 | zz | https://a\r\n\r\n";
    assert_eq!(read(strange), Some(Vec::new()));
}
