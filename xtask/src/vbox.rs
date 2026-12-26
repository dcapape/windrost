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
            "--memory",
            "256",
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

    pub fn screenshot(&self, png: &Path) -> Result {
        manage(&["controlvm", self.name, "screenshotpng", text(png)?]).map(drop)
    }

    /// Da de baja la máquina y borra sus archivos, incluido el disco. La ISO se
    /// conserva.
    pub fn delete(&self) -> Result {
        manage(&["unregistervm", self.name, "--delete"]).map(drop)
    }
}
