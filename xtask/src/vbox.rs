//! Handling of VirtualBox through VBoxManage.

use crate::{Result, clipboard, shared, stick};
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
#[cfg(windows)]
use std::os::windows::io::{AsRawHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(windows)]
use std::ptr;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub enum Firmware {
    Bios,
    Efi,
}

impl Firmware {
    pub fn name(self) -> &'static str {
        match self {
            Self::Bios => "bios",
            Self::Efi => "efi",
        }
    }
}

/// Where VirtualBox is told whether to heed the first disk of a controller when it asks for what was
/// written to really reach it.
fn ignore_flush(device: &str) -> String {
    // This one has another layer in between.
    let layer = if device == "virtio-scsi" {
        "AttachedDriver/"
    } else {
        ""
    };
    format!("VBoxInternal/Devices/{device}/0/LUN#0/{layer}Config/IgnoreFlush")
}

/// The other controllers for the disk.
#[derive(Clone, Copy, PartialEq)]
pub enum Storage {
    Sata,
    Nvme,
    Virtio,
}

/// What a machine made by hand may have in another way, with the name that VirtualBox gives it.
#[derive(Clone, Copy)]
pub enum Part {
    Disk(Storage),
    Network(&'static str),
    Graphics(&'static str),
    Sound(&'static str),
}

pub struct Vm<'a> {
    pub name: &'a str,
    /// Folder where VirtualBox stores the machine.
    pub folder: &'a Path,
    pub serial_log: &'a Path,
    /// Memory.
    pub megabytes: u32,
    pub processors: u32,
    /// Its disk is deleted afterwards, so nothing is lost if the power of this computer fails.
    pub is_temporary: bool,
}

/// One of the programs of VirtualBox, without the end of its name.
pub fn program(name: &str) -> PathBuf {
    let (variable, usual) = match cfg!(windows) {
        true => (
            "VBOX_MSI_INSTALL_PATH",
            r"C:\Program Files\Oracle\VirtualBox",
        ),
        false => ("VBOX_APP_HOME", "/usr/lib/virtualbox"),
    };
    let dir = std::env::var_os(variable).map_or_else(|| PathBuf::from(usual), PathBuf::from);
    dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

fn manage(args: &[&str]) -> Result<String> {
    let exe = program("VBoxManage");
    let mut command = Command::new(&exe);
    if !cfg!(windows) {
        // Without a language, as in the session of a server, it only takes paths in ASCII.
        command.env("LC_ALL", "C.UTF-8");
    }
    let out = command
        .args(args)
        .output()
        .map_err(|e| format!("could not run {}: {e}", exe.display()))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("VBoxManage {}:\n{stderr}", args.join(" ")).into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The two numbers of a USB device, written such as `0489:e0d8`.
fn numbers(device: &str) -> Result<(u16, u16)> {
    let wrong = || format!("«{device}» is not a pair of numbers such as 0489:e0d8");
    let (vendor, product) = device.split_once(':').ok_or_else(wrong)?;
    let number = |text: &str| u16::from_str_radix(text, 16).map_err(|_| wrong());
    Ok((number(vendor)?, number(product)?))
}

/// The USB hub of this Windows that a device is plugged into. `None` if Windows does not have it,
/// also because VirtualBox does.
pub fn hub_of(device: &str) -> Result<Option<String>> {
    if !cfg!(windows) {
        return Err("adapters can only be taken from Windows for now".into());
    }
    let (vendor, product) = numbers(device)?;
    let script = format!(
        "$device = Get-PnpDevice -PresentOnly | \
         Where-Object InstanceId -like 'USB\\VID_{vendor:04X}&PID_{product:04X}\\*' | \
         Select-Object -First 1; \
         (Get-PnpDeviceProperty -InstanceId $device.InstanceId -KeyName DEVPKEY_Device_Parent).Data"
    );
    let arguments = ["-NoProfile", "-NonInteractive", "-Command", &script];
    let out = Command::new("powershell").args(arguments).output()?;
    let hub = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    Ok(hub.starts_with("USB\\").then_some(hub))
}

/// What VirtualBox knows a USB device by, in one of its lists. `names` are those of its lines: that one
/// and the two numbers.
fn usb_id<'a>(list: &'a str, names: [&str; 3], wanted: (u16, u16)) -> Option<&'a str> {
    let (mut id, mut vendor) = ("", 0);
    for line in list.lines() {
        let Some((name, value)) = line.split_once([':', '=']) else {
            continue;
        };
        let value = value.trim().trim_matches('"');
        let number = || {
            let digits = value.split(' ').next().unwrap_or_default();
            u16::from_str_radix(digits.trim_start_matches("0x"), 16).unwrap_or(0)
        };
        // Some lists add which device it is.
        match name.trim_end_matches(|one: char| one.is_ascii_digit()) {
            name if name == names[0] => id = value,
            name if name == names[1] => vendor = number(),
            name if name == names[2] && (vendor, number()) == wanted => return Some(id),
            _ => {}
        }
    }
    None
}

fn text(path: &Path) -> Result<&str> {
    path.to_str().ok_or_else(|| "invalid path".into())
}

/// Creates a blank disk. With a fixed size, the file is the content as-is,
/// with 512 bytes more at the end.
pub fn create_disk(path: &Path, megabytes: u32) -> Result {
    manage(&[
        "createmedium",
        "disk",
        "--filename",
        text(path)?,
        "--size",
        &megabytes.to_string(),
        "--format",
        "VHD",
        "--variant",
        "Fixed",
    ])
    .map(drop)
}

/// The same for a test, which hardly writes to it: what has not been written takes up no room, and
/// VirtualBox does not have to fill it with zeros.
pub fn create_test_disk(path: &Path, megabytes: u32) -> Result {
    const COOKIE: &[u8; 8] = b"conectix";
    const NOTHING_FOLLOWS: u64 = u64::MAX;
    const FIXED: u32 = 2;
    const SECTOR: u64 = 512;
    let size = (megabytes as u64) << 20;
    // The geometry that the format asks for, which VirtualBox does not use.
    let total = (size / SECTOR) as u32;
    let (heads, sectors) = (16, 63);
    let cylinders = (total / (heads * sectors)).min(u16::MAX as u32);
    let geometry = cylinders << 16 | heads << 8 | sectors;
    // It only has to be different from those of the other disks.
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let mut hasher = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(&(path, now), &mut hasher);
    let unique = [
        std::hash::Hasher::finish(&hasher),
        now.as_nanos() as u64 ^ std::process::id() as u64,
    ];

    let mut footer = Vec::from(COOKIE);
    for value in [2, 0x1_0000_u32] {
        footer.extend(value.to_be_bytes());
    }
    footer.extend(NOTHING_FOLLOWS.to_be_bytes());
    footer.extend([0; 4]);
    footer.extend(b"mios\0\x01\0\0Wi2k");
    footer.extend(size.to_be_bytes());
    footer.extend(size.to_be_bytes());
    footer.extend(geometry.to_be_bytes());
    footer.extend(FIXED.to_be_bytes());
    let checksum_at = footer.len();
    footer.extend([0; 4]);
    footer.extend(unique.iter().flat_map(|half| half.to_be_bytes()));
    footer.resize(SECTOR as usize, 0);
    let checksum = !footer.iter().map(|&byte| byte as u32).sum::<u32>();
    footer[checksum_at..][..4].copy_from_slice(&checksum.to_be_bytes());

    let mut file = File::create(path)?;
    make_sparse(&file)?;
    file.seek(SeekFrom::Start(size))?;
    file.write_all(&footer)?;
    Ok(())
}

/// Other systems leave out by themselves what has not been written.
#[cfg(not(windows))]
fn make_sparse(_: &File) -> Result {
    Ok(())
}

#[cfg(windows)]
fn make_sparse(file: &File) -> Result {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn DeviceIoControl(
            file: RawHandle,
            code: u32,
            input: *const u8,
            input_size: u32,
            output: *mut u8,
            output_size: u32,
            written: *mut u32,
            overlapped: *const u8,
        ) -> i32;
    }
    const FSCTL_SET_SPARSE: u32 = 0x900C4;
    let mut written = 0;
    // SAFETY: the file is open, and this order has neither input nor output.
    let done = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_SPARSE,
            ptr::null(),
            0,
            ptr::null_mut(),
            0,
            &mut written,
            ptr::null(),
        )
    };
    match done {
        0 => Err(std::io::Error::last_os_error().into()),
        _ => Ok(()),
    }
}

/// Renames a disk that no running machine is using.
pub fn move_disk(from: &Path, to: &Path) -> Result {
    manage(&["modifymedium", "disk", text(from)?, "--move", text(to)?]).map(drop)
}

/// Removes a disk from VirtualBox's list. The file is kept.
pub fn forget_disk(path: &Path) -> Result {
    manage(&["closemedium", "disk", text(path)?]).map(drop)
}

/// Digits and signs of the Spanish layout: the key code and what it writes
/// alone, with uppercase and with AltGr.
const SIGNS: [(u8, [char; 3]); 18] = [
    (0x29, ['º', 'ª', '\\']),
    (0x02, ['1', '!', '|']),
    (0x03, ['2', '"', '@']),
    (0x04, ['3', '·', '#']),
    (0x05, ['4', '$', '\0']),
    (0x06, ['5', '%', '\0']),
    (0x07, ['6', '&', '¬']),
    (0x08, ['7', '/', '\0']),
    (0x09, ['8', '(', '\0']),
    (0x0A, ['9', ')', '\0']),
    (0x0B, ['0', '=', '\0']),
    (0x0C, ['\'', '?', '\0']),
    (0x0D, ['¡', '¿', '\0']),
    (0x1B, ['+', '*', ']']),
    (0x56, ['<', '>', '\0']),
    (0x33, [',', ';', '\0']),
    (0x34, ['.', ':', '\0']),
    (0x35, ['-', '_', '\0']),
];

/// A key's codes when pressed and when released.
fn scancodes(key: &str) -> Option<Vec<u8>> {
    const SHIFT: u8 = 0x2A;
    const CONTROL: u8 = 0x1D;
    const ALT: u8 = 0x38;
    const WINDOWS: u8 = 0x5B;
    let press = |code: u8| vec![code, code | 0x80];
    let extended = |code: u8| vec![0xE0, code, 0xE0, code | 0x80];
    let with = |modifier: u8, code: u8| vec![modifier, code, code | 0x80, modifier | 0x80];
    let alt_gr = |code: u8| vec![0xE0, 0x38, code, code | 0x80, 0xE0, 0xB8];
    let letter = |c: char| {
        const ROWS: [(&str, u8); 3] = [
            ("qwertyuiop", 0x10),
            ("asdfghjklñ", 0x1E),
            ("zxcvbnm", 0x2C),
        ];
        let place =
            |(row, first): (&str, u8)| Some(first + row.chars().position(|k| k == c)? as u8);
        ROWS.into_iter().find_map(place)
    };
    // By their codes: `<códigos 38 2a aa b8>`.
    if let Some(codes) = key.strip_prefix("<códigos ") {
        let codes = codes.trim_end_matches('>').split(' ');
        return codes
            .map(|code| u8::from_str_radix(code, 16).ok())
            .collect();
    }
    // With another key held down: `<mayús+fin>`, `<ctrl+v>`.
    let combined = key.strip_prefix('<').and_then(|key| key.strip_suffix('>'));
    if let Some((modifier, key)) = combined.and_then(|key| key.split_once('+')) {
        let modifier = match modifier {
            "mayús" => SHIFT,
            "ctrl" => CONTROL,
            "alt" => ALT,
            "win" => WINDOWS,
            _ => return None,
        };
        let key = match key.chars().count() {
            1 => key.to_owned(),
            _ => format!("<{key}>"),
        };
        let prefix: &[u8] = if modifier == WINDOWS { &[0xE0] } else { &[] };
        let (down, up) = ([modifier], [modifier | 0x80]);
        return Some([prefix, &down, &scancodes(&key)?, prefix, &up].concat());
    }
    Some(match key {
        "<intro>" => press(0x1C),
        "<atrás>" => press(0x0E),
        "<f1>" => press(0x3B),
        "<f2>" => press(0x3C),
        "<f3>" => press(0x3D),
        "<f4>" => press(0x3E),
        "<f5>" => press(0x3F),
        "<esc>" => press(0x01),
        "<tab>" => press(0x0F),
        "<alt>" => press(0x38),
        "<win>" => extended(WINDOWS),
        "<abajo>" => extended(0x50),
        "<arriba>" => extended(0x48),
        "<izquierda>" => extended(0x4B),
        "<derecha>" => extended(0x4D),
        "<inicio>" => extended(0x47),
        "<fin>" => extended(0x4F),
        "<supr>" => extended(0x53),
        " " => press(0x39),
        "´" => press(0x28),
        "è" => [press(0x1A), press(0x12)].concat(),
        "€" => alt_gr(0x12),
        "[" => alt_gr(0x1A),
        "{" => alt_gr(0x28),
        "}" => alt_gr(0x2B),
        _ => {
            let c = key.chars().next()?;
            let sign = SIGNS.iter().find(|(_, signs)| signs.contains(&c));
            if let Some(&(code, [alone, shifted, _])) = sign {
                return Some(match c {
                    _ if c == alone => press(code),
                    _ if c == shifted => with(SHIFT, code),
                    _ => alt_gr(code),
                });
            }
            match c.is_uppercase() {
                true => with(SHIFT, letter(c.to_lowercase().next()?)?),
                false => press(letter(c)?),
            }
        }
    })
}

/// Turns a mouse action into the moves and buttons that make it up. The machine's mouse
/// only knows how to move relative to where it is.
fn mouse_events(action: &str) -> Option<Vec<[i32; 4]>> {
    const LEFT: i32 = 1;
    const RIGHT: i32 = 2;
    /// The most that fits in a mouse event is 255.
    const STEP: i32 = 200;
    /// More than any screen: it takes the pointer to the corner.
    const FAR: i32 = 4000;
    let (name, arguments) = action.split_once(' ').unwrap_or((action, ""));
    let numbers = || {
        let (x, y) = arguments.split_once(',')?;
        Some((x.parse::<i32>().ok()?, y.parse::<i32>().ok()?))
    };
    let travel = |(mut x, mut y): (i32, i32), button: i32| {
        let mut events = Vec::new();
        while (x, y) != (0, 0) {
            let step = (x.clamp(-STEP, STEP), y.clamp(-STEP, STEP));
            events.push([step.0, step.1, 0, button]);
            (x, y) = (x - step.0, y - step.1);
        }
        events
    };
    let click = |button: i32| vec![[0, 0, 0, button], [0, 0, 0, 0]];
    Some(match name {
        "ir" => {
            // In the corner, a moment without moving: VirtualBox adds up what it has not yet
            // delivered, and the leftover from the arrival would eat part of the departure.
            let rest = vec![[0; 4]; 20];
            [travel((-FAR, -FAR), 0), rest, travel(numbers()?, 0)].concat()
        }
        "clic" => click(LEFT),
        "doble" => [click(LEFT), click(LEFT)].concat(),
        "derecho" => click(RIGHT),
        "arrastrar" => {
            let mut events = vec![[0, 0, 0, LEFT]];
            events.extend(travel(numbers()?, LEFT));
            events.push([0, 0, 0, 0]);
            events
        }
        // Upwards, like the Windows count: the reverse of VirtualBox.
        "rueda" => vec![[0, 0, -arguments.parse::<i32>().ok()?, 0]],
        _ => return None,
    })
}

/// A long text, which the test program also knows how to make.
fn lines(count: u32) -> String {
    (0..count).map(|line| format!("línea {line}\r\n")).collect()
}

impl Vm<'_> {
    pub fn exists(&self) -> Result<bool> {
        let quoted = format!("\"{}\" ", self.name);
        Ok(manage(&["list", "vms"])?
            .lines()
            .any(|l| l.starts_with(&quoted)))
    }

    fn info(&self, key: &str) -> Result<Option<String>> {
        let info = manage(&["showvminfo", self.name, "--machinereadable"])?;
        let value = info
            .lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
        Ok(value.map(|v| v.trim_matches('"').to_owned()))
    }

    pub fn is_on(&self) -> Result<bool> {
        let state = self.info("VMState")?.unwrap_or_default();
        Ok(!matches!(state.as_str(), "poweroff" | "aborted" | "saved"))
    }

    /// The state it is in if it stopped because of an error, such as a triple fault. Every now
    /// and then VirtualBox answers halfway, without the state: then it is unknown.
    pub fn crash(&self) -> Result<Option<String>> {
        let state = self.info("VMState")?;
        Ok(state.filter(|state| !matches!(state.as_str(), "running" | "starting")))
    }

    /// What VirtualBox keeps logging, and what it logs when starting. Deleted with the machine.
    pub fn logs(&self) -> [PathBuf; 2] {
        let folder = self.folder.join(self.name).join("Logs");
        ["VBox.log", "VBoxHardening.log"].map(|name| folder.join(name))
    }

    /// A process (the window, for example) may keep using the machine for a while
    /// after it is switched off, and meanwhile it cannot be modified.
    pub fn is_locked(&self) -> Result<bool> {
        Ok(self
            .info("SessionName")?
            .is_some_and(|name| !name.is_empty()))
    }

    pub fn create(&self) -> Result {
        manage(&[
            "createvm",
            "--name",
            self.name,
            "--ostype",
            "Other_64",
            "--basefolder",
            text(self.folder)?,
            "--register",
        ])?;
        manage(&[
            "modifyvm",
            self.name,
            "--graphicscontroller",
            "vboxvga",
            "--ioapic",
            "on",
            "--audio-enabled",
            "off",
            "--boot1",
            "dvd",
            "--boot2",
            "none",
            "--uart1",
            "0x3F8",
            "4",
            "--uart-mode1",
            "file",
            text(self.serial_log)?,
        ])?;
        manage(&["storagectl", self.name, "--name", "IDE", "--add", "ide"])?;
        Ok(())
    }

    /// The machine must be switched off. The disk goes on the primary IDE channel and the
    /// ISO on the secondary one.
    pub fn configure(
        &self,
        iso: &Path,
        disk: Option<&Path>,
        firmware: Firmware,
        network: bool,
    ) -> Result {
        // The card goes out to the Internet through Windows, and it cannot be entered
        // from outside. The clock is set to universal time, as the kernel reads it.
        manage(&[
            "modifyvm",
            self.name,
            "--memory",
            &self.megabytes.to_string(),
            // For a window as large as the screen of the computer.
            "--vram",
            "128",
            "--cpus",
            &self.processors.to_string(),
            "--firmware",
            firmware.name(),
            "--rtc-use-utc",
            "on",
            "--nic1",
            if network { "nat" } else { "none" },
            "--nic-type1",
            "82540EM",
        ])?;
        self.attach("1", "dvddrive", text(iso)?)?;
        if let Some(disk) = disk {
            // Early versions put the ISO here.
            let current = self.info("\"IDE-0-0\"")?.unwrap_or_default();
            if current.to_lowercase().ends_with(".iso") {
                self.attach("0", "dvddrive", "none")?;
            }
            self.attach("0", "hdd", text(disk)?)?;
            // By default it ignores it when the kernel asks for what was written to really
            // reach the disk, and a power cut on this machine could scramble it.
            self.heed_flush("piix3ide")?;
        }
        Ok(())
    }

    /// A PCI device that windrost does not drive: an old storage controller, with nothing on it. The
    /// machine must be switched off.
    pub fn add_spare_controller(&self) -> Result {
        let add = [
            "--name",
            "Spare",
            "--add",
            "scsi",
            "--controller",
            "LSILogic",
        ];
        manage(&[&["storagectl", self.name], &add[..]].concat()).map(drop)
    }

    /// Changes a part of the machine, which must be switched off and already have everything else.
    pub fn fit(&self, part: Part) -> Result {
        match part {
            Part::Disk(kind) => self.move_storage(kind),
            Part::Network(model) => {
                manage(&["modifyvm", self.name, "--nic-type1", model]).map(drop)
            }
            Part::Graphics(model) => {
                manage(&["modifyvm", self.name, "--graphicscontroller", model]).map(drop)
            }
            Part::Sound(model) => {
                manage(&["modifyvm", self.name, "--audio-controller", model]).map(drop)
            }
        }
    }

    /// Takes the disk to another controller, and the ISO too if it can be there.
    fn move_storage(&self, kind: Storage) -> Result {
        const NEW: &str = "Disk";
        let place = |port: &str| self.info(&format!("\"IDE-{port}-0\""));
        let (disk, iso) = (place("0")?, place("1")?);
        let disk = disk.ok_or("the machine has no disk")?;
        let (bus, controller, device) = match kind {
            Storage::Sata => ("sata", "IntelAhci", "ahci"),
            Storage::Nvme => ("pcie", "NVMe", "nvme"),
            Storage::Virtio => ("virtio", "VirtIO", "virtio-scsi"),
        };
        self.attach("0", "hdd", "none")?;
        // What is said of a disk that is not there keeps the machine from starting.
        manage(&["setextradata", self.name, &ignore_flush("piix3ide")])?;
        let add = ["--name", NEW, "--add", bus, "--controller", controller];
        let mut add = [&["storagectl", self.name], &add[..]].concat();
        if self.has_lazy_disk() {
            add.extend(["--hostiocache", "on"]);
        }
        manage(&add)?;
        let mut media = vec![("0", "hdd", disk.as_str())];
        if kind == Storage::Sata {
            // As a machine made by hand, which has no other one.
            manage(&["storagectl", self.name, "--name", "IDE", "--remove"])?;
            media.push((
                "1",
                "dvddrive",
                iso.as_deref().ok_or("the machine has no ISO")?,
            ));
        }
        for (port, what, medium) in media {
            let to = ["--storagectl", NEW, "--port", port, "--device", "0"];
            let medium = ["--type", what, "--medium", medium];
            manage(&[&["storageattach", self.name], &to[..], &medium].concat())?;
        }
        // As in `configure`.
        self.heed_flush(device)
    }

    /// On a server with hard drives, making sure of each thing takes so long, up to ten seconds, that
    /// the kernel takes the disk for broken. The cuts of power of the tests do not need it: they stop the
    /// machine, and this computer still has everything that it wrote.
    fn has_lazy_disk(&self) -> bool {
        self.is_temporary && !cfg!(windows)
    }

    fn heed_flush(&self, device: &str) -> Result {
        let ignores = if self.has_lazy_disk() { "1" } else { "0" };
        manage(&["setextradata", self.name, &ignore_flush(device), ignores]).map(drop)
    }

    /// Plugs an Intel HD Audio card into the machine, which must be switched off. It is heard on
    /// this Windows or, if a folder is given, it is saved there without being heard.
    pub fn plug_sound(&self, folder: Option<&Path>) -> Result {
        let driver = if folder.is_some() { "null" } else { "default" };
        manage(&[
            "modifyvm",
            self.name,
            "--audio-enabled",
            "on",
            "--audio-controller",
            "hda",
            "--audio-driver",
            driver,
            "--audio-out",
            "on",
            "--audio-in",
            // That of the tests is always silent. That of this Windows is only for whoever asks for
            // it in the settings of the machine.
            if folder.is_some() { "on" } else { "off" },
        ])?;
        if let Some(folder) = folder {
            const DEBUG: &str = "VBoxInternal2/Audio/Debug";
            let folder = text(folder)?;
            for (key, value) in [("Enabled", "1"), ("Level", "4"), ("PathOut", folder)] {
                manage(&["setextradata", self.name, &format!("{DEBUG}/{key}"), value])?;
            }
        }
        Ok(())
    }

    /// Gives the machine USB ports, where the devices of this computer can be plugged in.
    pub fn plug_usb(&self) -> Result {
        manage(&["modifyvm", self.name, "--usb-xhci", "on"]).map(drop)
    }

    /// Takes a device from this Windows, known by its two numbers (`0489:e0d8`), and plugs it into the
    /// machine, which must be on. Returns what it is known by to give it back.
    pub fn take_usb(&self, device: &str) -> Result<String> {
        const USUAL: Duration = Duration::from_secs(8);
        /// Someone has to do it by hand.
        const LONGEST: Duration = Duration::from_secs(600);
        let wanted = numbers(device)?;
        let hub = hub_of(device)?.ok_or_else(|| format!("Windows does not have {device}"))?;
        // `usbattach` alone also compares what the device says of itself, which may not be read when it
        // comes back. This only looks at the numbers.
        let (vendor, product) = (format!("{:04X}", wanted.0), format!("{:04X}", wanted.1));
        let place = ["usbfilter", "add", "0", "--target", self.name];
        let filter = ["--name", "adapter", "--action", "hold"];
        let numbers = ["--vendorid", &vendor, "--productid", &product];
        manage(&[&place[..], &filter, &numbers].concat())?;
        let list = manage(&["list", "usbhost"])?;
        let id = usb_id(&list, ["UUID", "VendorId", "ProductId"], wanted)
            .ok_or_else(|| format!("VirtualBox does not see {device}"))?;
        // If it is refused, the filter is enough once the device is plugged in again.
        if let Err(error) = manage(&["controlvm", self.name, "usbattach", id]) {
            println!("{error}");
        }

        // VirtualBox says yes right away, but the device only arrives once Windows has let go of it, and
        // it may be known by something else then.
        let start = Instant::now();
        let mut has_warned = false;
        while start.elapsed() < LONGEST {
            let machine = manage(&["showvminfo", self.name, "--machinereadable"])?;
            let names = ["USBAttachActive", "USBAttachVendorId", "USBAttachProductId"];
            if let Some(id) = usb_id(&machine, names, wanted) {
                return Ok(id.into());
            }
            if start.elapsed() > USUAL && !std::mem::replace(&mut has_warned, true) {
                println!(
                    "Windows does not let go of the device. Unplug it and plug it in again now or, \
                     if it is inside the computer, restart its hub as administrator, with \
                     everything that is on it:\n\
                     pnputil /restart-device \"{hub}\""
                );
            }
            thread::sleep(Duration::from_millis(500));
        }
        Err(
            "Windows has not let go of the device: VirtualBox may take it when it is plugged in \
             again, until all of VirtualBox is closed"
                .into(),
        )
    }

    /// Gives back what `take_usb` has taken.
    pub fn return_usb(&self, id: &str) -> Result {
        manage(&["controlvm", self.name, "usbdetach", id]).map(drop)
    }

    /// The keyboard and the mouse, by USB instead of by their old port.
    pub fn use_usb_input(&self) -> Result {
        let devices = ["--keyboard", "usb", "--mouse", "usb"];
        manage(&[&["modifyvm", self.name][..], &devices].concat()).map(drop)
    }

    /// A screen that feels several fingers, by USB.
    pub fn use_touch_screen(&self) -> Result {
        manage(&["modifyvm", self.name, "--mouse", "usbmultitouch"]).map(drop)
    }

    /// Puts fingers on the screen. Between semicolons go the places of all those that there are at a
    /// time, such as `100,200 300,200`, or `-` for each one that is not, or how long to wait, such as `=500`.
    fn use_fingers(&self, steps: &str) -> Result {
        if cfg!(windows) {
            return Err("only on Linux is it known how to put fingers on the screen".into());
        }
        let script = format!(
            "import time, vboxapi
manager = vboxapi.VirtualBoxManager(None, None)
session = manager.getSessionObject()
machine = manager.getVirtualBox().findMachine({:?})
machine.lockMachine(session, manager.constants.LockType_Shared)
mouse = session.console.mouse
before, start = {{}}, time.monotonic()
for step in {steps:?}.split(';'):
    if step.startswith('='):
        time.sleep(int(step[1:]) / 1000)
        continue
    # VirtualBox counts from one.
    places = {{n: [int(at) + 1 for at in one.split(',')] for n, one in enumerate(step.split()) if ',' in one}}
    all = [(x | y << 16 | n << 32 | 3 << 40) for n, (x, y) in places.items()]
    # Of those that are no longer there, it is said where they were.
    all += [(x | y << 16 | n << 32) for n, (x, y) in before.items() if n not in places]
    if all:
        mouse.putEventMultiTouch(len(all), all, True, int((time.monotonic() - start) * 1000))
    before = places
    time.sleep(0.03)
session.unlockMachine()
",
            self.name
        );
        let out = Command::new("python3").arg("-c").arg(script).output()?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!("could not put the fingers:\n{stderr}").into());
        }
        Ok(())
    }

    /// A USB disc drive, with a disc in it.
    pub fn plug_usb_disc(&self, iso: &Path) -> Result {
        manage(&["storagectl", self.name, "--name", "USB", "--add", "usb"])?;
        let place = ["--storagectl", "USB", "--port", "0", "--type", "dvddrive"];
        let disc = ["--medium", text(iso)?];
        manage(&[&["storageattach", self.name][..], &place, &disc].concat()).map(drop)
    }

    /// Leaves it without the disc, so that it starts from something else.
    pub fn take_disc_out(&self) -> Result {
        self.attach("1", "dvddrive", "none")
    }

    /// Gives it a place for USB sticks.
    pub fn add_sticks(&self) -> Result {
        manage(&["storagectl", self.name, "--name", "USB", "--add", "usb"]).map(drop)
    }

    /// The one that the test plugs in and out.
    fn stick(&self) -> &'static stick::Shape {
        match self.name {
            name if name.ends_with("usb-eject") => &stick::EJECTED,
            name if name.ends_with("device-notices") => &stick::NOTICED,
            _ => &stick::USUAL,
        }
    }

    /// Plugs a stick into one of the ports, also with the machine on, or unplugs it.
    pub fn plug_stick(&self, port: &str, stick: Option<&Path>) -> Result {
        let place = ["--storagectl", "USB", "--port", port, "--type", "hdd"];
        let medium = ["--medium", stick.map_or(Ok("none"), text)?];
        manage(&[&["storageattach", self.name][..], &place, &medium].concat()).map(drop)
    }

    /// A Bluetooth radio on the second serial port: the one that is listening on that port of this
    /// Windows.
    pub fn plug_radio(&self, port: u16) -> Result {
        let address = format!("127.0.0.1:{port}");
        let place = ["--uart2", "0x2F8", "3"];
        let mode = ["--uart-mode2", "tcpclient", &address];
        manage(&[&["modifyvm", self.name][..], &place, &mode].concat()).map(drop)
    }

    /// Shares a folder of this Windows, with the drive it is given or none. With the machine on, it
    /// is only until it is switched off.
    pub fn share(&self, name: &str, folder: &Path, drive: &str, is_on: bool) -> Result {
        let mut args = vec!["sharedfolder", "add", self.name, "--name", name];
        args.extend(["--hostpath", text(folder)?, "--automount"]);
        if !drive.is_empty() {
            args.extend(["--auto-mount-point", drive]);
        }
        if name == shared::ONLY_READ {
            args.push("--readonly");
        }
        if is_on {
            args.push("--transient");
        }
        manage(&args).map(drop)
    }

    fn stop_sharing(&self, name: &str) -> Result {
        let args = [
            "sharedfolder",
            "remove",
            self.name,
            "--name",
            name,
            "--transient",
        ];
        manage(&args).map(drop)
    }

    /// Lets the machine reach the servers of this Windows that only accept
    /// local connections, through the gateway address.
    pub fn reach_localhost(&self) -> Result {
        let option = "--nat-localhostreachable1";
        manage(&["modifyvm", self.name, option, "on"]).map(drop)
    }

    /// Leaves the machine without a disk. The file is kept.
    pub fn remove_disk(&self) -> Result {
        let current = self.info("\"IDE-0-0\"")?.unwrap_or_default();
        if current.is_empty() || current == "none" {
            return Ok(());
        }
        self.attach("0", "hdd", "none")
    }

    fn attach(&self, port: &str, kind: &str, medium: &str) -> Result {
        manage(&[
            "storageattach",
            self.name,
            "--storagectl",
            "IDE",
            "--port",
            port,
            "--device",
            "0",
            "--type",
            kind,
            "--medium",
            medium,
        ])
        .map(drop)
    }

    pub fn start(&self, frontend: &str) -> Result {
        manage(&["startvm", self.name, "--type", frontend]).map(drop)
    }

    pub fn power_off(&self) -> Result {
        manage(&["controlvm", self.name, "poweroff"]).map(drop)
    }

    /// Saves the state of the machine, which stops, and brings it back after a while. What it has
    /// written by the serial port, which VirtualBox starts again, is kept.
    fn save_and_return(&self, ms: u64) -> Result {
        let has_clipboard = clipboard::is_started();
        manage(&["controlvm", self.name, "savestate"])?;
        clipboard::stop();
        while self.is_locked()? {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        let written = [
            std::fs::read(self.earlier_log()).unwrap_or_default(),
            std::fs::read(self.serial_log)?,
        ];
        std::fs::write(self.earlier_log(), written.concat())?;
        std::fs::remove_file(self.serial_log)?;
        std::thread::sleep(std::time::Duration::from_millis(ms));
        match has_clipboard {
            true => {
                clipboard::start(self.name)?;
                self.turn_clipboard_on()
            }
            false => self.start("headless"),
        }
    }

    /// What it wrote by the serial port before its state was saved.
    pub fn earlier_log(&self) -> PathBuf {
        self.serial_log.with_extension("before.log")
    }

    /// Everything that it has written by the serial port.
    pub fn output(&self) -> Vec<u8> {
        let logs = [&self.earlier_log(), self.serial_log];
        logs.map(|log| std::fs::read(log).unwrap_or_default())
            .concat()
    }

    /// Where the folders that it shares are.
    pub fn shared(&self) -> PathBuf {
        shared::place(self.folder, self.name)
    }

    /// With the machine on.
    pub fn turn_clipboard_on(&self) -> Result {
        let mode = ["clipboard", "mode", "bidirectional"];
        manage(&[&["controlvm", self.name], &mode[..]].concat()).map(drop)
    }

    /// Text goes in both directions between the clipboard of the computer and that of the machine,
    /// which must be switched off. Only the first time: afterwards, what the user chooses in the
    /// window stays.
    pub fn offer_clipboard(&self) -> Result {
        const OFFERED: &str = "mi-os/ClipboardOffered";
        if manage(&["getextradata", self.name, OFFERED])?.contains("Value: 1") {
            return Ok(());
        }
        manage(&["modifyvm", self.name, "--clipboard-mode", "bidirectional"])?;
        manage(&["setextradata", self.name, OFFERED, "1"]).map(drop)
    }

    /// Moves it from where it is: horizontal, vertical, wheel and buttons.
    fn move_mouse(&self, events: &[[i32; 4]]) -> Result {
        self.use_mouse("PutMouseEvent", events.iter().copied())
    }

    /// Puts the pointer in a place of the screen, as when it goes over the window of the machine
    /// without capturing the mouse, and presses each of the buttons.
    fn place_mouse(&self, place: &str, buttons: &[i32]) -> Result {
        let (x, y) = place.split_once(',').ok_or("a place is missing")?;
        // VirtualBox counts from one.
        let (x, y) = (x.parse::<i32>()? + 1, y.parse::<i32>()? + 1);
        let events = buttons.iter().map(|&buttons| [x, y, 0, buttons]);
        self.use_mouse("PutMouseEventAbsolute", events)
    }

    /// `VBoxManage` cannot move the mouse, but VirtualBox's COM interface can. Each event is the
    /// horizontal, the vertical, the wheel and the buttons.
    fn use_mouse(&self, method: &str, events: impl Iterator<Item = [i32; 4]>) -> Result {
        let mut command = match cfg!(windows) {
            true => {
                let mut command = Command::new("powershell");
                command.args(["-NoProfile", "-NonInteractive", "-Command"]);
                command.arg(self.powershell(method, events));
                command
            }
            false => {
                let mut command = Command::new("python3");
                command.arg("-c").arg(self.python(method, events));
                command
            }
        };
        let out = command.output()?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!("could not move the mouse:\n{stderr}").into());
        }
        Ok(())
    }

    /// Outside Windows, that interface is reached with the `vboxapi` that VirtualBox installs.
    fn python(&self, method: &str, events: impl Iterator<Item = [i32; 4]>) -> String {
        // There the names start with a small letter.
        let method = method.replacen('P', "p", 1);
        let events: Vec<[i32; 4]> = events.collect();
        format!(
            "import time, vboxapi
manager = vboxapi.VirtualBoxManager(None, None)
session = manager.getSessionObject()
machine = manager.getVirtualBox().findMachine({:?})
machine.lockMachine(session, manager.constants.LockType_Shared)
mouse = session.console.mouse
# What PowerShell takes to start: without it, two clicks that are apart are a double one.
time.sleep(0.7)
for x, y, wheel, buttons in {events:?}:
    mouse.{method}(x, y, wheel, 0, buttons)
    time.sleep(0.015)
session.unlockMachine()
",
            self.name
        )
    }

    fn powershell(&self, method: &str, events: impl Iterator<Item = [i32; 4]>) -> String {
        let mut script = format!(
            "$ErrorActionPreference = 'Stop'
            $machine = (New-Object -ComObject VirtualBox.VirtualBox).FindMachine('{}')
            $session = New-Object -ComObject VirtualBox.Session
            $machine.LockMachine($session, 1)
            $mouse = $session.Console.Mouse\n",
            self.name
        );
        for [x, y, wheel, buttons] in events {
            script += &format!("$mouse.{method}({x}, {y}, {wheel}, 0, {buttons})\n");
            script += "Start-Sleep -Milliseconds 15\n";
        }
        script + "$session.UnlockMachine()"
    }

    /// Types a text with the Spanish layout. Characterless keys and mouse
    /// actions go between angle brackets, as does `<foto nombre>`, which saves the
    /// screen in the machine's folder, and `<pausa ms>`, which stops the machine for a while.
    /// Those of `integration` are what is done from the window of VirtualBox.
    pub fn type_keys(&self, text: &str) -> Result {
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            let key = match rest.split_once('>') {
                Some((name, _)) if c == '<' => &rest[..name.len() + 1],
                _ => &rest[..c.len_utf8()],
            };
            rest = &rest[key.len()..];
            if let Some(name) = key.strip_prefix("<foto ") {
                // A moment, so the screen is up to date.
                std::thread::sleep(std::time::Duration::from_millis(300));
                let name = name.trim_end_matches('>');
                self.screenshot(&self.folder.join(format!("{name}.png")))?;
                continue;
            }
            if let Some(ms) = key.strip_prefix("<esperar ") {
                let ms = ms.trim_end_matches('>').parse()?;
                std::thread::sleep(std::time::Duration::from_millis(ms));
                continue;
            }
            if let Some(ms) = key.strip_prefix("<pausa ") {
                // The whole machine, as when the computer sleeps.
                let ms = ms.trim_end_matches('>').parse()?;
                manage(&["controlvm", self.name, "pause"])?;
                std::thread::sleep(std::time::Duration::from_millis(ms));
                manage(&["controlvm", self.name, "resume"])?;
                continue;
            }
            if let Some(ms) = key.strip_prefix("<mantener ") {
                // With the button held down for a while, and a screenshot before releasing it.
                let ms = ms.trim_end_matches('>').parse()?;
                self.move_mouse(&[[0, 0, 0, 1]])?;
                std::thread::sleep(std::time::Duration::from_millis(ms));
                self.screenshot(&self.folder.join("pulsado.png"))?;
                self.move_mouse(&[[0, 0, 0, 0]])?;
                continue;
            }
            if self.integration(key.trim_matches(['<', '>']))? {
                continue;
            }
            if let Some(events) = mouse_events(key.trim_matches(['<', '>'])) {
                self.move_mouse(&events)?;
                continue;
            }
            let codes = scancodes(key).ok_or_else(|| format!("do not know how to type {key}"))?;
            let codes: Vec<String> = codes.iter().map(|code| format!("{code:02x}")).collect();
            let mut args = vec!["controlvm", self.name, "keyboardputscancode"];
            args.extend(codes.iter().map(String::as_str));
            manage(&args)?;
        }
        Ok(())
    }

    /// Returns whether it is one of these actions.
    fn integration(&self, action: &str) -> Result<bool> {
        const LEFT: i32 = 1;
        let (name, arguments) = action.split_once(' ').unwrap_or((action, ""));
        match name {
            "poner" => self.place_mouse(arguments, &[0])?,
            "pulsar" => self.place_mouse(arguments, &[LEFT, 0])?,
            "dedos" => self.use_fingers(arguments)?,
            "ventana" => {
                let (width, height) = arguments.split_once(',').ok_or("a size is missing")?;
                let hint = ["setvideomodehint", width, height, "32"];
                manage(&[&["controlvm", self.name], &hint[..]].concat())?;
            }
            "botón" => {
                manage(&["controlvm", self.name, "acpipowerbutton"])?;
            }
            "guardar" => self.save_and_return(arguments.parse()?)?,
            // In these, a bar is a new line.
            "copiar" => clipboard::copy(&arguments.replace('|', "\r\n"))?,
            "copiar-líneas" => clipboard::copy(&lines(arguments.parse()?))?,
            "pegado" => clipboard::wait_for(&arguments.replace('|', "\r\n"))?,
            "pegado-líneas" => clipboard::wait_for(&lines(arguments.parse()?))?,
            "copiar-imagen" => clipboard::copy_image(arguments)?,
            "pegada-imagen" => clipboard::wait_for_image(arguments)?,
            "compartir" => {
                let folder = shared::folder(&self.shared(), shared::LATER);
                self.share(shared::LATER, &folder, "", true)?;
            }
            "enchufar" => self.plug_stick("1", Some(&self.stick().path(self.folder)))?,
            // The one it has started from.
            "sacar" => self.plug_stick("0", None)?,
            // With the same that does the cuts, which does not know how the machine has gone.
            "revisar" => {
                let stick = self.folder.join(format!("{arguments}.vhd"));
                stick::check(&stick)?;
            }
            "meter" => {
                let stick = self.folder.join(format!("{arguments}.vhd"));
                self.plug_stick("0", Some(&stick))?;
            }
            "desenchufar" => {
                self.plug_stick("1", None)?;
                // Without a file to look at, nobody has written in it.
                if arguments.is_empty() {
                    return Ok(true);
                }
                let (name, text) = arguments.split_once('=').ok_or("the text is missing")?;
                if stick::look(self.stick(), self.folder, name)? != text.as_bytes() {
                    return Err(format!("{name} is not in the stick as it was written").into());
                }
            }
            "no-compartir" => self.stop_sharing(shared::LATER)?,
            "crear-fuera" => shared::write(&self.shared(), arguments)?,
            "fuera" => shared::wait_for(&self.shared(), arguments)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub fn screenshot(&self, png: &Path) -> Result {
        manage(&["controlvm", self.name, "screenshotpng", text(png)?]).map(drop)
    }

    /// Deregisters the machine and deletes its files, including the disk. The ISO is
    /// kept.
    pub fn delete(&self) -> Result {
        manage(&["unregistervm", self.name, "--delete"]).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_usb_devices() {
        const HOST: [&str; 3] = ["UUID", "VendorId", "ProductId"];
        const MACHINE: [&str; 3] = ["USBAttachActive", "USBAttachVendorId", "USBAttachProductId"];
        let host = "Host USB Devices:\n\n\
                    UUID:               one\nVendorId:           0x30c9 (30C9)\n\
                    ProductId:          0x0057 (0057)\nPort:               1\n\n\
                    UUID:               two\nVendorId:           0x0489 (0489)\n\
                    ProductId:          0xe0d8 (E0D8)\n";
        let filter = "USBFilterVendorId1=\"0489\"\nUSBFilterProductId1=\"e0d8\"\n";
        let machine = "USBAttachActive1=\"three\"\nUSBAttachVendorId1=\"0x0489\"\n\
                       USBAttachProductId1=\"0xe0d8\"\n";
        let wanted = numbers("0489:e0d8").unwrap();
        assert_eq!(usb_id(host, HOST, wanted), Some("two"));
        assert_eq!(usb_id(host, HOST, (0x30c9, 0xe0d8)), None);
        assert_eq!(usb_id(filter, MACHINE, wanted), None);
        assert_eq!(usb_id(machine, MACHINE, wanted), Some("three"));
    }
}
