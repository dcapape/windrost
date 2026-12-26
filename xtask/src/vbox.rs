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

/// Códigos de una tecla al pulsarla y al soltarla.
fn scancodes(key: &str) -> Option<Vec<u8>> {
    const SHIFT: u8 = 0x2A;
    const CONTROL: u8 = 0x1D;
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
    Some(match key {
        "<intro>" => press(0x1C),
        "<atrás>" => press(0x0E),
        "<f1>" => press(0x3B),
        "<arriba>" => extended(0x48),
        "<izquierda>" => extended(0x4B),
        "<inicio>" => extended(0x47),
        "<fin>" => extended(0x4F),
        "<supr>" => extended(0x53),
        "<ctrl+c>" => with(CONTROL, 0x2E),
        " " => press(0x39),
        "." => press(0x34),
        "´" => press(0x28),
        "è" => [press(0x1A), press(0x12)].concat(),
        "!" => with(SHIFT, 0x02),
        "@" => alt_gr(0x03),
        "€" => alt_gr(0x12),
        _ => {
            let c = key.chars().next()?;
            match c.is_uppercase() {
                true => with(SHIFT, letter(c.to_lowercase().next()?)?),
                false => press(letter(c)?),
            }
        }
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

    /// La CPU virtual se ha detenido por un error, como un triple fallo.
    pub fn has_crashed(&self) -> Result<bool> {
        let state = self.info("VMState")?.unwrap_or_default();
        Ok(!matches!(state.as_str(), "running" | "starting"))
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
            "--cpus",
            "1",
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
        }
        Ok(())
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

    /// Teclea un texto con la distribución española. Las teclas sin carácter van
    /// entre ángulos.
    pub fn type_keys(&self, text: &str) -> Result {
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            let key = match rest.split_once('>') {
                Some((name, _)) if c == '<' => &rest[..name.len() + 1],
                _ => &rest[..c.len_utf8()],
            };
            rest = &rest[key.len()..];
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
