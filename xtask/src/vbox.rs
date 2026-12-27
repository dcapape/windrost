//! Manejo de VirtualBox a través de VBoxManage.

use crate::Result;
use std::path::{Path, PathBuf};
use std::process::Command;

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

pub struct Vm<'a> {
    pub name: &'a str,
    /// Carpeta donde VirtualBox guarda la máquina.
    pub folder: &'a Path,
    pub serial_log: &'a Path,
    /// Memoria.
    pub megabytes: u32,
    pub processors: u32,
}

fn manage(args: &[&str]) -> Result<String> {
    let dir = std::env::var_os("VBOX_MSI_INSTALL_PATH").map_or_else(
        || PathBuf::from(r"C:\Program Files\Oracle\VirtualBox"),
        PathBuf::from,
    );
    let exe = dir.join("VBoxManage.exe");
    let out = Command::new(&exe)
        .args(args)
        .output()
        .map_err(|e| format!("no se pudo ejecutar {}: {e}", exe.display()))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("VBoxManage {}:\n{stderr}", args.join(" ")).into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn text(path: &Path) -> Result<&str> {
    path.to_str().ok_or_else(|| "ruta no válida".into())
}

/// Crea un disco en blanco. De tamaño fijo, el archivo es el contenido tal cual,
/// con 512 bytes más al final.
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

/// Cambia de nombre un disco que no usa ninguna máquina encendida.
pub fn move_disk(from: &Path, to: &Path) -> Result {
    manage(&["modifymedium", "disk", text(from)?, "--move", text(to)?]).map(drop)
}

/// Quita un disco de la lista de VirtualBox. El archivo se conserva.
pub fn forget_disk(path: &Path) -> Result {
    manage(&["closemedium", "disk", text(path)?]).map(drop)
}

/// Cifras y signos de la distribución española: código de la tecla y lo que escribe
/// sola, con mayúsculas y con AltGr.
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

/// Códigos de una tecla al pulsarla y al soltarla.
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
    // Con otra tecla pulsada: `<mayús+fin>`, `<ctrl+v>`.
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

/// Pasa una acción del ratón a los movimientos y botones que la forman. El ratón de
/// la máquina solo sabe moverse respecto a donde está.
fn mouse_events(action: &str) -> Option<Vec<[i32; 4]>> {
    const LEFT: i32 = 1;
    const RIGHT: i32 = 2;
    /// Lo más que cabe en un aviso del ratón es 255.
    const STEP: i32 = 200;
    /// Más que cualquier pantalla: lleva a la esquina.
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
            // En la esquina, un momento sin moverse: VirtualBox suma lo que aún no ha
            // entregado, y lo que sobra de la llegada se comería parte de la salida.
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
        // Hacia arriba, como la cuenta Windows: al revés que VirtualBox.
        "rueda" => vec![[0, 0, -arguments.parse::<i32>().ok()?, 0]],
        _ => return None,
    })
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

    /// En qué estado está si se ha detenido por un error, como un triple fallo. Muy de vez
    /// en cuando VirtualBox contesta a medias, sin el estado: entonces no se sabe.
    pub fn crash(&self) -> Result<Option<String>> {
        let state = self.info("VMState")?;
        Ok(state.filter(|state| !matches!(state.as_str(), "running" | "starting")))
    }

    /// Lo que va apuntando VirtualBox, y lo que apunta al encender. Se borra con la máquina.
    pub fn logs(&self) -> [PathBuf; 2] {
        let folder = self.folder.join(self.name).join("Logs");
        ["VBox.log", "VBoxHardening.log"].map(|name| folder.join(name))
    }

    /// Un proceso (la ventana, por ejemplo) puede seguir usando la máquina un
    /// rato después de apagarla, y mientras tanto no se puede modificar.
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
            "--vram",
            "16",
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

    /// La máquina debe estar apagada. El disco va en el canal IDE principal y la
    /// ISO en el secundario.
    pub fn configure(
        &self,
        iso: &Path,
        disk: Option<&Path>,
        firmware: Firmware,
        network: bool,
    ) -> Result {
        // La tarjeta sale a Internet a través de Windows, y desde fuera no se puede
        // entrar. El reloj va en hora universal, como lo lee el núcleo.
        manage(&[
            "modifyvm",
            self.name,
            "--memory",
            &self.megabytes.to_string(),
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
            // Las primeras versiones ponían aquí la ISO.
            let current = self.info("\"IDE-0-0\"")?.unwrap_or_default();
            if current.to_lowercase().ends_with(".iso") {
                self.attach("0", "dvddrive", "none")?;
            }
            self.attach("0", "hdd", text(disk)?)?;
            // De fábrica no hace caso cuando el núcleo pide que lo escrito llegue al disco
            // de verdad, y un corte de luz en este equipo podría desordenarlo.
            const HEED_FLUSH: &str = "VBoxInternal/Devices/piix3ide/0/LUN#0/Config/IgnoreFlush";
            manage(&["setextradata", self.name, HEED_FLUSH, "0"])?;
        }
        Ok(())
    }

    /// Deja que la máquina llegue a los servidores de este Windows que solo atienden
    /// conexiones locales, por la dirección de la puerta de enlace.
    pub fn reach_localhost(&self) -> Result {
        let option = "--nat-localhostreachable1";
        manage(&["modifyvm", self.name, option, "on"]).map(drop)
    }

    /// Deja la máquina sin disco. El archivo se conserva.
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

    /// `VBoxManage` no sabe mover el ratón, pero la interfaz COM de VirtualBox sí.
    fn move_mouse(&self, events: &[[i32; 4]]) -> Result {
        let mut script = format!(
            "$ErrorActionPreference = 'Stop'
            $machine = (New-Object -ComObject VirtualBox.VirtualBox).FindMachine('{}')
            $session = New-Object -ComObject VirtualBox.Session
            $machine.LockMachine($session, 1)
            $mouse = $session.Console.Mouse\n",
            self.name
        );
        for [x, y, wheel, buttons] in events {
            script += &format!(
                "$mouse.PutMouseEvent({x}, {y}, {wheel}, 0, {buttons})
                Start-Sleep -Milliseconds 15\n"
            );
        }
        script += "$session.UnlockMachine()";
        let out = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .output()?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!("no se pudo mover el ratón:\n{stderr}").into());
        }
        Ok(())
    }

    /// Teclea un texto con la distribución española. Las teclas sin carácter y las
    /// acciones del ratón van entre ángulos, y también `<foto nombre>`, que guarda la
    /// pantalla en la carpeta de la máquina.
    pub fn type_keys(&self, text: &str) -> Result {
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            let key = match rest.split_once('>') {
                Some((name, _)) if c == '<' => &rest[..name.len() + 1],
                _ => &rest[..c.len_utf8()],
            };
            rest = &rest[key.len()..];
            if let Some(name) = key.strip_prefix("<foto ") {
                // Un momento, para que la pantalla esté al día.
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
            if let Some(ms) = key.strip_prefix("<mantener ") {
                // Con el botón pulsado un rato, y una foto antes de soltarlo.
                let ms = ms.trim_end_matches('>').parse()?;
                self.move_mouse(&[[0, 0, 0, 1]])?;
                std::thread::sleep(std::time::Duration::from_millis(ms));
                self.screenshot(&self.folder.join("pulsado.png"))?;
                self.move_mouse(&[[0, 0, 0, 0]])?;
                continue;
            }
            if let Some(events) = mouse_events(key.trim_matches(['<', '>'])) {
                self.move_mouse(&events)?;
                continue;
            }
            let codes = scancodes(key).ok_or_else(|| format!("no sé teclear {key}"))?;
            let codes: Vec<String> = codes.iter().map(|code| format!("{code:02x}")).collect();
            let mut args = vec!["controlvm", self.name, "keyboardputscancode"];
            args.extend(codes.iter().map(String::as_str));
            manage(&args)?;
        }
        Ok(())
    }

    pub fn screenshot(&self, png: &Path) -> Result {
        manage(&["controlvm", self.name, "screenshotpng", text(png)?]).map(drop)
    }

    /// Da de baja la máquina y borra sus archivos, incluido el disco. La ISO se
    /// conserva.
    pub fn delete(&self) -> Result {
        manage(&["unregistervm", self.name, "--delete"]).map(drop)
    }
}
