//! Control of third-party components: which there are, what new versions they have and
//! how to change them without breaking anything.

use crate::{Result, WINDOWS, read, root};
use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

// The same catalog the manager carries.
#[allow(dead_code)]
#[path = "../../usuario/gestor/src/catalog.rs"]
mod catalog;
// And what it understands of the list of Rustyard, which is tested here.
#[allow(dead_code)]
#[path = "../../usuario/gestor/src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "../../usuario/gestor/src/rustyard.rs"]
mod rustyard;

const INVENTORY: &str = "components.txt";
const REPORT: &str = "COMPONENTS.md";
const LIMINE: &str = "https://github.com/limine-bootloader/limine";
const LIMINE_FILES: [&str; 4] = [
    "limine-bios.sys",
    "limine-bios-cd.bin",
    "limine-uefi-cd.bin",
    "BOOTX64.EFI",
];
/// The fonts, with the files used from each one and their license.
const FONTS: [(&str, &[&str]); 6] = [
    ("selawik", &["selawk.ttf", "selawkb.ttf", "LICENSE.txt"]),
    (
        "cousine",
        &["Cousine-Regular.ttf", "Cousine-Bold.ttf", "OFL.txt"],
    ),
    (
        "arimo",
        &[
            "Arimo-Regular.ttf",
            "Arimo-Italic.ttf",
            "Arimo-Bold.ttf",
            "Arimo-BoldItalic.ttf",
            "OFL.txt",
        ],
    ),
    (
        "tinos",
        &[
            "Tinos-Regular.ttf",
            "Tinos-Italic.ttf",
            "Tinos-Bold.ttf",
            "Tinos-BoldItalic.ttf",
            "OFL.txt",
        ],
    ),
    (
        "notosanssymbols2",
        &["NotoSansSymbols2-Regular.ttf", "OFL.txt"],
    ),
    ("notosanssymbols", &["NotoSansSymbols[wght].ttf", "OFL.txt"]),
];
/// The font pack: more fonts to write with, all of them free. Three have the widths of fonts of
/// Windows that documents ask for (see `usuario/gdi32/src/folder.rs`).
const FONT_PACK: [(&str, &[&str]); 18] = [
    (
        "carlito",
        &[
            "Carlito-Regular.ttf",
            "Carlito-Italic.ttf",
            "Carlito-Bold.ttf",
            "Carlito-BoldItalic.ttf",
            "OFL.txt",
        ],
    ),
    (
        "caladea",
        &[
            "Caladea-Regular.ttf",
            "Caladea-Italic.ttf",
            "Caladea-Bold.ttf",
            "Caladea-BoldItalic.ttf",
            "OFL.txt",
        ],
    ),
    (
        "gelasio",
        &[
            "Gelasio-Regular.ttf",
            "Gelasio-Italic.ttf",
            "Gelasio-Bold.ttf",
            "Gelasio-BoldItalic.ttf",
            "OFL.txt",
        ],
    ),
    (
        "atkinsonhyperlegible",
        &[
            "AtkinsonHyperlegible-Regular.ttf",
            "AtkinsonHyperlegible-Italic.ttf",
            "AtkinsonHyperlegible-Bold.ttf",
            "AtkinsonHyperlegible-BoldItalic.ttf",
            "OFL.txt",
        ],
    ),
    (
        "alegreyasans",
        &[
            "AlegreyaSans-Regular.ttf",
            "AlegreyaSans-Italic.ttf",
            "AlegreyaSans-Bold.ttf",
            "AlegreyaSans-BoldItalic.ttf",
            "OFL.txt",
        ],
    ),
    (
        "gentiumplus",
        &[
            "GentiumPlus-Regular.ttf",
            "GentiumPlus-Italic.ttf",
            "GentiumPlus-Bold.ttf",
            "GentiumPlus-BoldItalic.ttf",
            "OFL.txt",
        ],
    ),
    (
        "crimsontext",
        &[
            "CrimsonText-Regular.ttf",
            "CrimsonText-Italic.ttf",
            "CrimsonText-Bold.ttf",
            "CrimsonText-BoldItalic.ttf",
            "OFL.txt",
        ],
    ),
    (
        "imfellenglish",
        &["IMFeENrm28P.ttf", "IMFeENit28P.ttf", "OFL.txt"],
    ),
    (
        "ibmplexmono",
        &[
            "IBMPlexMono-Regular.ttf",
            "IBMPlexMono-Italic.ttf",
            "IBMPlexMono-Bold.ttf",
            "IBMPlexMono-BoldItalic.ttf",
            "OFL.txt",
        ],
    ),
    (
        "courierprime",
        &[
            "CourierPrime-Regular.ttf",
            "CourierPrime-Italic.ttf",
            "CourierPrime-Bold.ttf",
            "CourierPrime-BoldItalic.ttf",
            "OFL.txt",
        ],
    ),
    ("vt323", &["VT323-Regular.ttf", "OFL.txt"]),
    ("pressstart2p", &["PressStart2P-Regular.ttf", "OFL.txt"]),
    ("bebasneue", &["BebasNeue-Regular.ttf", "OFL.txt"]),
    ("abrilfatface", &["AbrilFatface-Regular.ttf", "OFL.txt"]),
    ("lobster", &["Lobster-Regular.ttf", "OFL.txt"]),
    (
        "comicneue",
        &[
            "ComicNeue-Regular.ttf",
            "ComicNeue-Italic.ttf",
            "ComicNeue-Bold.ttf",
            "ComicNeue-BoldItalic.ttf",
            "OFL.txt",
        ],
    ),
    ("patrickhand", &["PatrickHand-Regular.ttf", "OFL.txt"]),
    (
        "unifrakturmaguntia",
        &["UnifrakturMaguntia-Book.ttf", "OFL.txt"],
    ),
];
/// The name in Windows of the ones that stand in for its fonts: some programs open the file itself.
const WINDOWS_NAMES: [(&str, &str); 22] = [
    ("selawk.ttf", "segoeui.ttf"),
    ("selawkb.ttf", "segoeuib.ttf"),
    ("Arimo-Regular.ttf", "arial.ttf"),
    ("Arimo-Italic.ttf", "ariali.ttf"),
    ("Arimo-Bold.ttf", "arialbd.ttf"),
    ("Arimo-BoldItalic.ttf", "arialbi.ttf"),
    ("Tinos-Regular.ttf", "times.ttf"),
    ("Tinos-Italic.ttf", "timesi.ttf"),
    ("Tinos-Bold.ttf", "timesbd.ttf"),
    ("Tinos-BoldItalic.ttf", "timesbi.ttf"),
    ("Carlito-Regular.ttf", "calibri.ttf"),
    ("Carlito-Italic.ttf", "calibrii.ttf"),
    ("Carlito-Bold.ttf", "calibrib.ttf"),
    ("Carlito-BoldItalic.ttf", "calibriz.ttf"),
    ("Caladea-Regular.ttf", "cambria.ttf"),
    ("Caladea-Italic.ttf", "cambriai.ttf"),
    ("Caladea-Bold.ttf", "cambriab.ttf"),
    ("Caladea-BoldItalic.ttf", "cambriaz.ttf"),
    ("Gelasio-Regular.ttf", "georgia.ttf"),
    ("Gelasio-Italic.ttf", "georgiai.ttf"),
    ("Gelasio-Bold.ttf", "georgiab.ttf"),
    ("Gelasio-BoldItalic.ttf", "georgiaz.ttf"),
];
/// The Unix commands, shipped with windrost.
const COREUTILS: &str = "https://github.com/uutils/coreutils";
const COREUTILS_FILES: [&str; 2] = ["coreutils.exe", "LICENSE"];
/// The notepad, also shipped with windrost.
const NOTEPAD: &str = "https://github.com/claudehenchoz/notepad0";
const NOTEPAD_FILES: [&str; 2] = ["notepad0.exe", "LICENSE"];
/// And the task manager.
const TASKS: &str = "https://github.com/aufkrawall/taskman";
const TASKS_FILES: [&str; 2] = ["taskman.exe", "LICENSE"];
/// And the one that installs programs from the Windows catalog.
const PINGET: &str = "https://github.com/Devolutions/pinget";
const PINGET_FILES: [&str; 2] = ["pinget.exe", "LICENSE"];
/// And the desktop, from the copy with the changes for windrost. It is built here.
const DESKTOP: &str = "https://github.com/dcapape/RustShell";
const DESKTOP_BRANCH: &str = "mi-os";
const DESKTOP_NAME: &str = "rustshell";
const DESKTOP_FILES: [&str; 2] = ["rust-shell.exe", "LICENSE"];
/// And the settings, which are ours but are also for Windows, and so have a repository of their own.
/// They are built and published there.
const SETTINGS: &str = "https://github.com/dcapape/windrost-settings";
const SETTINGS_NAME: &str = "windrost-settings";
const SETTINGS_FILES: [&str; 2] = ["windrost-settings.exe", "LICENSE"];
/// And `bash` and `git`, from the code their authors publish on crates.io, with the changes of
/// `terceros`, which has a folder for each one. They are built here too.
const BASH: &str = "brush-shell";
const BASH_FILES: [&str; 2] = ["brush.exe", "LICENSE"];
const GIT: &str = "grit-git";
const GIT_FILES: [&str; 2] = ["grit-git.exe", "LICENSE"];
/// The folder of the changes to the code of others.
const CHANGED: &str = "terceros";
const CRATES: &str = "https://static.crates.io/crates";
/// And the font the icons come from, which publishes no releases.
const ICONS: &str = "https://github.com/microsoft/fluentui-system-icons";
const ICONS_NAME: &str = "iconos";
const ICONS_FILES: [&str; 2] = ["FluentSystemIcons-Regular.ttf", "LICENSE"];
/// And the store for programs written in Rust. It is built with changes for windrost, each time a
/// version comes out, by branch `mi-os` of this copy.
const RUSTYARD: &str = "https://github.com/dcapape/rustyard";
const RUSTYARD_SOURCE: &str = "https://github.com/rustyardorg/rustyard";
const RUSTYARD_FILES: [&str; 2] = ["rustyard.exe", "LICENSE"];
/// The media player, with the library that plays, which is also separate for them.
const PLAYFORGE: &str = "https://github.com/zheerkhalid/playforge";
const LIBMPV: &str = "https://github.com/mpv-player/mpv";
pub const PLAYFORGE_FILES: [&str; 10] = [
    "PlayForge.exe",
    "libmpv-2.dll",
    "LICENSE.txt",
    "LICENSE.libmpv.txt",
    "NOTICE.txt",
    "shaders/grayscale.glsl",
    "shaders/night-warm.glsl",
    "shaders/sharpen.glsl",
    "shaders/vibrance.glsl",
    "shaders/vignette.glsl",
];
/// And the file manager.
const ARKE: &str = "https://github.com/Koimsurai/Arke";
pub const ARKE_FILES: [&str; 3] = ["arke.exe", "THIRD_PARTY_LICENSES.md", "LICENSE"];
/// And the web browser, from the copy with the changes for windrost, which builds it.
const SANDERLING: &str = "https://github.com/dcapape/sanderling";
pub const SANDERLING_FILES: [&str; 9] = [
    "sanderling.exe",
    "LICENSE.txt",
    "README.txt",
    "SOURCE.txt",
    "THIRD-PARTY-LICENSES.txt",
    "extensions/README.txt",
    "lists/README.txt",
    "lists/easylist.txt",
    "lists/easyprivacy.txt",
];
/// The firmware of the adapters, as Linux distributes it: each file is from its manufacturer, which
/// lets it be distributed as it is.
const FIRMWARE: &str = "https://gitlab.com/kernel-firmware/linux-firmware";
const FIRMWARE_NAME: &str = "linux-firmware";
const FIRMWARE_FILES: [&str; 169] = [
    "LICENSES/LICENCE.NXP",
    "LICENSES/LICENCE.broadcom-bcm43xx",
    "LICENSES/LICENCE.cypress",
    "LICENSES/LICENCE.iwlwifi-firmware",
    "LICENSES/LICENCE.mediatek",
    "LICENSES/LICENCE.open-ath9k-htc-firmware",
    "LICENSES/LICENCE.ralink-a-mediatek-company-firmware",
    "LICENSES/LICENCE.ralink-firmware.txt",
    "LICENSES/LICENCE.rtlwifi-firmware.txt",
    "LICENSES/LICENSE.QualcommAtheros-ath10k",
    "ath10k/QCA6174/hw2.1/board-2.bin",
    "ath10k/QCA6174/hw2.1/firmware-5.bin",
    "ath10k/QCA6174/hw2.1/notice_ath10k_firmware-5.txt",
    "ath10k/QCA6174/hw3.0/board-2.bin",
    "ath10k/QCA6174/hw3.0/firmware-6.bin",
    "ath10k/QCA6174/hw3.0/notice_ath10k_firmware-6.txt",
    "ath10k/QCA9377/hw1.0/board-2.bin",
    "ath10k/QCA9377/hw1.0/firmware-6.bin",
    "ath10k/QCA9377/hw1.0/notice_ath10k_firmware-6.txt",
    "ath10k/QCA9887/hw1.0/board.bin",
    "ath10k/QCA9887/hw1.0/firmware-5.bin",
    "ath10k/QCA9887/hw1.0/notice_ath10k_firmware-5.txt",
    "ath10k/QCA988X/hw2.0/board.bin",
    "ath10k/QCA988X/hw2.0/firmware-5.bin",
    "ath10k/QCA988X/hw2.0/notice_ath10k_firmware-5.txt",
    "ath11k/QCA2066/hw2.1/Notice.txt",
    "ath11k/QCA2066/hw2.1/amss.bin",
    "ath11k/QCA2066/hw2.1/board-2.bin",
    "ath11k/QCA2066/hw2.1/m3.bin",
    "ath11k/QCA6390/hw2.0/Notice.txt",
    "ath11k/QCA6390/hw2.0/amss.bin",
    "ath11k/QCA6390/hw2.0/board-2.bin",
    "ath11k/QCA6390/hw2.0/m3.bin",
    "ath11k/QCA6698AQ/hw2.1/Notice.txt",
    "ath11k/QCA6698AQ/hw2.1/amss.bin",
    "ath11k/QCA6698AQ/hw2.1/board-2.bin",
    "ath11k/QCA6698AQ/hw2.1/m3.bin",
    "ath11k/WCN6855/hw2.0/Notice.txt",
    "ath11k/WCN6855/hw2.0/amss.bin",
    "ath11k/WCN6855/hw2.0/board-2.bin",
    "ath11k/WCN6855/hw2.0/m3.bin",
    "ath11k/WCN6855/hw2.0/regdb.bin",
    "ath12k/WCN7850/hw2.0/Notice.txt",
    "ath12k/WCN7850/hw2.0/amss.bin",
    "ath12k/WCN7850/hw2.0/board-2.bin",
    "ath12k/WCN7850/hw2.0/m3.bin",
    "ath9k_htc/htc_7010-1.4.0.fw",
    "ath9k_htc/htc_9271-1.4.0.fw",
    "brcm/brcmfmac43143.bin",
    "brcm/brcmfmac43236b.bin",
    "brcm/brcmfmac43242a.bin",
    "brcm/brcmfmac4350-pcie.bin",
    "brcm/brcmfmac4350c2-pcie.bin",
    "brcm/brcmfmac43569.bin",
    "brcm/brcmfmac4358-pcie.bin",
    "brcm/brcmfmac43602-pcie.bin",
    "brcm/brcmfmac4366b-pcie.bin",
    "brcm/brcmfmac4366c-pcie.bin",
    "brcm/brcmfmac4371-pcie.bin",
    "brcm/brcmfmac4373.bin",
    "cypress/cyfmac4356-pcie.bin",
    "cypress/cyfmac4356-pcie.clm_blob",
    "cypress/cyfmac43570-pcie.bin",
    "cypress/cyfmac43570-pcie.clm_blob",
    "cypress/cyfmac54591-pcie.bin",
    "cypress/cyfmac54591-pcie.clm_blob",
    "intel/iwlwifi/iwlwifi-3160-17.ucode",
    "intel/iwlwifi/iwlwifi-3168-29.ucode",
    "intel/iwlwifi/iwlwifi-7260-17.ucode",
    "intel/iwlwifi/iwlwifi-7265-17.ucode",
    "intel/iwlwifi/iwlwifi-7265D-29.ucode",
    "intel/iwlwifi/iwlwifi-8000C-36.ucode",
    "intel/iwlwifi/iwlwifi-8265-36.ucode",
    "intel/iwlwifi/iwlwifi-9000-pu-b0-jf-b0-46.ucode",
    "intel/iwlwifi/iwlwifi-9260-th-b0-jf-b0-46.ucode",
    "intel/iwlwifi/iwlwifi-Qu-b0-hr-b0-77.ucode",
    "intel/iwlwifi/iwlwifi-Qu-b0-jf-b0-77.ucode",
    "intel/iwlwifi/iwlwifi-Qu-c0-hr-b0-77.ucode",
    "intel/iwlwifi/iwlwifi-Qu-c0-jf-b0-77.ucode",
    "intel/iwlwifi/iwlwifi-QuZ-a0-hr-b0-77.ucode",
    "intel/iwlwifi/iwlwifi-QuZ-a0-jf-b0-77.ucode",
    "intel/iwlwifi/iwlwifi-bz-b0-fm-c0-93.ucode",
    "intel/iwlwifi/iwlwifi-bz-b0-fm-c0.pnvm",
    "intel/iwlwifi/iwlwifi-bz-b0-gf-a0-92.ucode",
    "intel/iwlwifi/iwlwifi-bz-b0-gf-a0.pnvm",
    "intel/iwlwifi/iwlwifi-bz-b0-hr-b0-93.ucode",
    "intel/iwlwifi/iwlwifi-bz-b0-hr-b0.pnvm",
    "intel/iwlwifi/iwlwifi-cc-a0-77.ucode",
    "intel/iwlwifi/iwlwifi-gl-c0-fm-c0-92.ucode",
    "intel/iwlwifi/iwlwifi-gl-c0-fm-c0.pnvm",
    "intel/iwlwifi/iwlwifi-ma-b0-gf-a0-89.ucode",
    "intel/iwlwifi/iwlwifi-ma-b0-gf-a0.pnvm",
    "intel/iwlwifi/iwlwifi-ma-b0-gf4-a0-89.ucode",
    "intel/iwlwifi/iwlwifi-ma-b0-gf4-a0.pnvm",
    "intel/iwlwifi/iwlwifi-ma-b0-hr-b0-89.ucode",
    "intel/iwlwifi/iwlwifi-so-a0-gf-a0-72.ucode",
    "intel/iwlwifi/iwlwifi-so-a0-gf-a0.pnvm",
    "intel/iwlwifi/iwlwifi-so-a0-gf4-a0-72.ucode",
    "intel/iwlwifi/iwlwifi-so-a0-gf4-a0.pnvm",
    "intel/iwlwifi/iwlwifi-so-a0-hr-b0-72.ucode",
    "intel/iwlwifi/iwlwifi-so-a0-jf-b0-72.ucode",
    "intel/iwlwifi/iwlwifi-ty-a0-gf-a0-72.ucode",
    "intel/iwlwifi/iwlwifi-ty-a0-gf-a0.pnvm",
    "mediatek/mt7601u.bin",
    "mediatek/mt7610e.bin",
    "mediatek/mt7610u.bin",
    "mediatek/mt7650e.bin",
    "mediatek/mt7662.bin",
    "mediatek/mt7662_rom_patch.bin",
    "mediatek/mt7927/WIFI_MT6639_PATCH_MCU_2_1_hdr.bin",
    "mediatek/mt7927/WIFI_RAM_CODE_MT6639_2_1.bin",
    "mediatek/mt7928/CBMCU_CODE_MT7935_1_1.bin",
    "mediatek/mt7928/WIFI_MT7935_PATCH_MCU_1_1_hdr.bin",
    "mediatek/mt7928/WIFI_MT7935_PHY_RAM_CODE_1_1.bin",
    "mediatek/mt7928/WIFI_RAM_CODE_MT7935_1_1.bin",
    "mediatek/BT_RAM_CODE_MT7902_1_1_hdr.bin",
    "mediatek/BT_RAM_CODE_MT7922_1_1_hdr.bin",
    "mediatek/BT_RAM_CODE_MT7961_1_2_hdr.bin",
    "mediatek/BT_RAM_CODE_MT7961_1a_2_hdr.bin",
    "mediatek/WIFI_MT7902_patch_mcu_1_1_hdr.bin",
    "mediatek/WIFI_MT7922_patch_mcu_1_1_hdr.bin",
    "mediatek/WIFI_MT7961_patch_mcu_1_2_hdr.bin",
    "mediatek/WIFI_MT7961_patch_mcu_1a_2_hdr.bin",
    "mediatek/WIFI_RAM_CODE_MT7902_1.bin",
    "mediatek/WIFI_RAM_CODE_MT7922_1.bin",
    "mediatek/WIFI_RAM_CODE_MT7961_1.bin",
    "mediatek/WIFI_RAM_CODE_MT7961_1a.bin",
    "mediatek/mt7925/BT_RAM_CODE_MT7925_1_1_hdr.bin",
    "mediatek/mt7925/WIFI_MT7925_PATCH_MCU_1_1_hdr.bin",
    "mediatek/mt7925/WIFI_RAM_CODE_MT7925_1_1.bin",
    "mrvl/pcie8897_uapsta.bin",
    "mrvl/pcieuart8997_combo_v4.bin",
    "mrvl/pcieusb8997_combo_v4.bin",
    "mrvl/usb8766_uapsta.bin",
    "mrvl/usb8797_uapsta.bin",
    "mrvl/usb8801_uapsta.bin",
    "mrvl/usbusb8997_combo_v4.bin",
    "rt2561.bin",
    "rt2561s.bin",
    "rt2661.bin",
    "rt2860.bin",
    "rt2870.bin",
    "rt3290.bin",
    "rt73.bin",
    "rtw88/rtw8723d_fw.bin",
    "rtw88/rtw8812a_fw.bin",
    "rtw88/rtw8814a_fw.bin",
    "rtw88/rtw8821a_fw.bin",
    "rtw88/rtw8821c_fw.bin",
    "rtw88/rtw8822b_fw.bin",
    // Of the Radeon of the Ryzen 6000.
    "amdgpu/yellow_carp_ce.bin",
    "amdgpu/yellow_carp_dmcub.bin",
    "amdgpu/yellow_carp_me.bin",
    "amdgpu/yellow_carp_mec.bin",
    "amdgpu/yellow_carp_mec2.bin",
    "amdgpu/yellow_carp_pfp.bin",
    "amdgpu/yellow_carp_rlc.bin",
    "amdgpu/yellow_carp_sdma.bin",
    "amdgpu/yellow_carp_ta.bin",
    "amdgpu/yellow_carp_toc.bin",
    "amdgpu/yellow_carp_vcn.bin",
    "LICENSES/LICENSE.amdgpu",
    "rtw88/rtw8822c_fw.bin",
    "rtw89/rtw8851b_fw-1.bin",
    "rtw89/rtw8852a_fw-1.bin",
    "rtw89/rtw8852b_fw-2.bin",
    "rtw89/rtw8852bt_fw-1.bin",
    "rtw89/rtw8852c_fw-2.bin",
    "rtw89/rtw8922a_fw-4.bin",
];
/// Next to each font and third-party program, the version that was downloaded.
const FONT_VERSION: &str = "version.txt";
const SELAWIK: &str = "https://github.com/microsoft/Selawik";
const GOOGLE_FONTS: &str = "https://github.com/google/fonts";
/// Where Google Fonts takes Arimo and Tinos from. Here Arimo also has a file for each style, instead
/// of a single variable one.
const GOOGLE_FONTS_SOURCES: &str = "https://github.com/googlefonts";
/// And Gelasio, which Google Fonts only has as a variable one.
const GELASIO: &str = "https://github.com/googlefonts/Gelasio";
/// Prebuilt Mesa comes from here: upstream only publishes the code. Of everything there, the
/// two parts that draw on the CPU are used: llvmpipe for OpenGL and lavapipe for Vulkan.
const MESA: &str = "https://github.com/mmozeiko/build-mesa";
const MESA_SOURCE: &str = "https://gitlab.freedesktop.org/mesa/mesa";
const MESA_FILES: [&str; 2] = ["opengl32.dll", "LICENSE.txt"];
const LAVAPIPE_FILES: [&str; 2] = ["vulkan_lvp.dll", "LICENSE.txt"];
/// Direct3D, translated to Vulkan.
const DXVK: &str = "https://github.com/doitsujin/dxvk";
const DXVK_FILES: [&str; 6] = [
    "d3d8.dll",
    "d3d9.dll",
    "d3d10core.dll",
    "d3d11.dll",
    "dxgi.dll",
    "LICENSE.txt",
];
/// And Direct3D 12, by others and also translated to Vulkan.
const VKD3D: &str = "https://github.com/HansKristian-Work/vkd3d-proton";
const VKD3D_NAME: &str = "vkd3d-proton";
const VKD3D_FILES: [&str; 3] = ["d3d12.dll", "d3d12core.dll", "LICENSE.txt"];
/// Where GitHub serves the individual files of a repository.
const RAW: &str = "https://raw.githubusercontent.com";

pub const USAGE: &str = "\
Usage: cargo xtask components [order]

  (no order)    regenerates COMPONENTS.md with everything that is used
  check         fails if COMPONENTS.md is not up to date
  prepare       downloads Limine, the fonts, coreutils, notepad0, taskman, Pinget,
                Rustyard, PlayForge, the desktop, the settings, Mesa, lavapipe,
                DXVK and vkd3d-proton, if not already there
  news          shows which components have a new version
  update [name [version]]
                changes that component, runs all the tests and, if any fails,
                puts everything back as it was. With no name, every library with
                a compatible version";

pub fn run(args: &[&str]) -> Result {
    match *args {
        [] => {
            fs::write(root().join(REPORT), report()?)?;
            println!("{REPORT} generated");
            Ok(())
        }
        ["check"] => check(),
        ["prepare"] => prepare(),
        ["news"] => news(),
        ["update"] => update_compatible(),
        ["update", name] => update(name, None),
        ["update", name, version] => update(name, Some(version)),
        _ => Err(USAGE.into()),
    }
}

struct Tool {
    name: String,
    version: String,
    origin: String,
    license: String,
    purpose: String,
}

struct Library {
    name: String,
    version: String,
    purpose: String,
}

fn text(name: &str) -> Result<String> {
    Ok(String::from_utf8(read(&root().join(name))?)?)
}

/// Lines of a section of the inventory, split into fields.
fn section(name: &str) -> Result<Vec<Vec<String>>> {
    let inventory = text(INVENTORY)?;
    let start = format!("[{name}]");
    let lines = inventory.lines().skip_while(|line| *line != start).skip(1);
    Ok(lines
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.split('|').map(|field| field.trim().into()).collect())
        .collect())
}

/// What is not a Rust library: the "Tools" and "Fonts" sections.
fn tools(name: &str) -> Result<Vec<Tool>> {
    let tool = |fields: Vec<String>| match <[String; 5]>::try_from(fields) {
        Ok([name, version, origin, license, purpose]) => Ok(Tool {
            name,
            version,
            origin,
            license,
            purpose,
        }),
        Err(fields) => Err(format!("{INVENTORY}: incomplete line: {fields:?}").into()),
    };
    section(name)?.into_iter().map(tool).collect()
}

/// Start of the line that pins a library's version in `Cargo.toml`.
fn pin(name: &str) -> String {
    format!("\n{name} = {{ version = \"=")
}

fn pinned(manifest: &str, name: &str) -> Option<String> {
    let (_, rest) = manifest.split_once(&pin(name))?;
    Some(rest.split_once('"')?.0.into())
}

/// Deliberately chosen libraries. All must have a pinned version and say
/// what they are for.
fn libraries() -> Result<Vec<Library>> {
    let manifest = text("Cargo.toml")?.replace('\r', "");
    let mut libraries = Vec::new();
    for fields in section("Libraries")? {
        let [name, purpose] = <[String; 2]>::try_from(fields)
            .map_err(|fields| format!("{INVENTORY}: incomplete line: {fields:?}"))?;
        let version = pinned(&manifest, &name)
            .ok_or_else(|| format!("Cargo.toml does not pin the version of {name} with \"=\""))?;
        libraries.push(Library {
            name,
            version,
            purpose,
        });
    }
    let declared = manifest.split_once("[workspace.dependencies]");
    let declared = declared.map_or("", |(_, rest)| rest.split("\n[").next().unwrap_or(""));
    let names = declared.lines().filter(|line| !line.starts_with('#'));
    for name in names.filter_map(|line| Some(line.split_once(" = ")?.0)) {
        if !libraries.iter().any(|library| library.name == name) {
            return Err(format!("{name} is in Cargo.toml and missing from {INVENTORY}").into());
        }
    }
    Ok(libraries)
}

/// Some versions carry, after a '+', data that does not count when comparing them.
fn without_metadata(version: &str) -> &str {
    version.split('+').next().unwrap_or(version)
}

fn output(command: &mut Command) -> Result<String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command
        .current_dir(root())
        .output()
        .map_err(|e| format!("could not run {name}: {e}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(format!("{name} has failed:\n{error}").into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Every library that ends up in some package, with the ones they drag in:
/// name, version, license and origin.
fn compiled() -> Result<BTreeSet<[String; 4]>> {
    let mut result = BTreeSet::new();
    // The kernel is built for another target: that shows whether it ends up depending on anything.
    for target in [WINDOWS, "x86_64-unknown-none"] {
        let tree = output(Command::new(env!("CARGO")).args([
            "tree",
            "--locked",
            "--workspace",
            "--edges=normal,build",
            "--prefix=none",
            "--no-dedupe",
            "--target",
            target,
            "--format={p}|{l}|{r}",
        ]))?;
        for line in tree.lines() {
            let mut fields = line.split('|');
            let mut next = || fields.next().unwrap_or_default().trim();
            let (package, license, origin) = (next(), next(), next());
            // Our own packages carry their folder after them.
            let own = package.contains(['/', '\\']);
            if let (false, Some((name, version))) = (own, package.split_once(" v")) {
                let version = version.split(' ').next().unwrap_or_default();
                // Some use the slash to mean "OR".
                let license = license.replace(" / ", "/").replace('/', " OR ");
                let fields = [name, version, &license, origin];
                result.insert(fields.map(str::to_owned));
            }
        }
    }
    Ok(result)
}

fn report() -> Result<String> {
    let mut report = String::from(
        "# windrost components\n\n\
         Everything third-party that windrost uses. This file is generated by `cargo xtask components`: \
         do not edit it by hand.\n\n\
         - `cargo xtask components news` says what has a new version.\n\
         - `cargo xtask components update <name>` changes it and runs the tests; if \
         they fail, it puts everything back as it was.\n",
    );
    for name in ["Tools", "Fonts"] {
        write!(
            report,
            "\n## {name}\n\n\
             | Name | Version | License | Purpose |\n|---|---|---|---|\n"
        )?;
        for tool in tools(name)? {
            writeln!(
                report,
                "| [{}]({}) | {} | {} | {} |",
                tool.name, tool.origin, tool.version, tool.license, tool.purpose
            )?;
        }
    }

    let direct = libraries()?;
    let compiled = compiled()?;
    write!(
        report,
        "\n## Chosen libraries\n\n\
         `fontdue` draws the glyphs: at build time, the console ones, and inside `gdi32.dll`, \
         the window ones. `ttf-parser` reads fonts in `dwrite.dll` and `fontview.exe`. \
         `tiny-skia` fills the shapes of `d2d1.dll` and the letters of `fontview.exe`. \
         `weezl` and `zune-jpeg` open the GIF and JPEG images of `oleaut32.dll` and `gdiplus.dll`. \
         `puressh` brings `scp.exe`, `rsurl`, `curl.exe`, `ash` is only used by `vulkan.exe`, \
         `tar`, `flate2` and `zip` are of `tar.exe`, and the rest, `gestor.exe` and, to \
         check certificates, `crypt32.dll`.\n\n\
         | Name | Version | License | Purpose |\n|---|---|---|---|\n"
    )?;
    let find = |library: &Library| {
        let same = |found: &&[String; 4]| {
            found[0] == library.name && without_metadata(&found[1]) == library.version
        };
        compiled.iter().find(same)
    };
    for library in &direct {
        let [name, version, license, origin] = find(library)
            .ok_or_else(|| format!("{} {} is not used", library.name, library.version))?;
        let purpose = &library.purpose;
        writeln!(
            report,
            "| [{name}]({origin}) | {version} | {license} | {purpose} |"
        )?;
    }

    let indirect: Vec<_> = compiled
        .iter()
        .filter(|found| !direct.iter().any(|library| library.name == found[0]))
        .collect();
    write!(
        report,
        "\n## Libraries brought in by the above\n\n\
         There are {}, with the exact version pinned in `Cargo.lock`.\n\n\
         | Name | Version | License |\n|---|---|---|\n",
        indirect.len()
    )?;
    for [name, version, license, origin] in indirect {
        writeln!(report, "| [{name}]({origin}) | {version} | {license} |")?;
    }

    write!(
        report,
        "\n## Apps the manager installs\n\n\
         They do not ship inside windrost. `gestor install` downloads the latest version from the \
         official repository, and `gestor outdated` and `gestor update` keep them up to date.\n\n\
         | Name | License | Purpose |\n|---|---|---|\n"
    )?;
    for app in catalog::apps().filter(|app| app.program.is_ok()) {
        let (id, repository) = (app.id, app.repository);
        let (license, purpose) = (app.license, app.purpose);
        writeln!(
            report,
            "| [{id}](https://github.com/{repository}) | {license} | {purpose} |"
        )?;
    }
    Ok(report)
}

/// Checks that what is used matches what the inventory says.
pub fn check() -> Result {
    let current = text(REPORT).unwrap_or_default().replace('\r', "");
    if current != report()? {
        return Err(format!("{REPORT} is not up to date: run \"cargo xtask components\"").into());
    }
    let limine = tool("limine")?;
    if !limine_is(&root().join("third_party/limine"), &limine.version)? {
        let version = limine.version;
        return Err(format!(
            "third_party/limine is not {version}: run \"cargo xtask components prepare\""
        )
        .into());
    }
    for (name, _) in pinned_files() {
        let version = tool(name)?.version;
        if !font_is(&font_folder(name), name, &version) {
            return Err(format!(
                "third_party/{name} is not {version}: run \"cargo xtask components prepare\""
            )
            .into());
        }
    }
    let rust = output(Command::new("rustc").arg("--version"))?;
    let installed = rust.split(' ').nth(1).unwrap_or_default();
    let expected = tool("rust")?.version;
    if installed != expected {
        println!("Warning: the inventory says Rust {expected} and {installed} is installed");
    }
    Ok(())
}

fn tool(name: &str) -> Result<Tool> {
    let mut all = tools("Tools")?;
    all.extend(tools("Fonts")?);
    let found = all.into_iter().find(|tool| tool.name == name);
    Ok(found.ok_or_else(|| format!("{name} is not in {INVENTORY}"))?)
}

/// Limine carries its version inside.
fn limine_is(folder: &Path, version: &str) -> Result<bool> {
    let wanted = format!("Limine {version}");
    let data = read(&folder.join(LIMINE_FILES[0]))?;
    Ok(data
        .windows(wanted.len())
        .any(|part| part == wanted.as_bytes()))
}

/// What is downloaded and carries its version beside it: the fonts and third-party programs.
fn pinned_files() -> impl Iterator<Item = (&'static str, &'static [&'static str])> {
    let mesa: (_, &'static [_]) = ("mesa", &MESA_FILES);
    let lavapipe: (_, &'static [_]) = ("lavapipe", &LAVAPIPE_FILES);
    let dxvk: (_, &'static [_]) = ("dxvk", &DXVK_FILES);
    let vkd3d: (_, &'static [_]) = (VKD3D_NAME, &VKD3D_FILES);
    let coreutils: (_, &'static [_]) = ("coreutils", &COREUTILS_FILES);
    let notepad: (_, &'static [_]) = ("notepad0", &NOTEPAD_FILES);
    let tasks: (_, &'static [_]) = ("taskman", &TASKS_FILES);
    let pinget: (_, &'static [_]) = ("pinget", &PINGET_FILES);
    let rustyard: (_, &'static [_]) = ("rustyard", &RUSTYARD_FILES);
    let playforge: (_, &'static [_]) = ("playforge", &PLAYFORGE_FILES);
    let sanderling: (_, &'static [_]) = ("sanderling", &SANDERLING_FILES);
    let arke: (_, &'static [_]) = ("arke", &ARKE_FILES);
    let desktop: (_, &'static [_]) = (DESKTOP_NAME, &DESKTOP_FILES);
    let settings: (_, &'static [_]) = (SETTINGS_NAME, &SETTINGS_FILES);
    let bash: (_, &'static [_]) = (BASH, &BASH_FILES);
    let git: (_, &'static [_]) = (GIT, &GIT_FILES);
    let icons: (_, &'static [_]) = (ICONS_NAME, &ICONS_FILES);
    let firmware: (_, &'static [_]) = (FIRMWARE_NAME, &FIRMWARE_FILES);
    let programs = [
        coreutils, notepad, tasks, pinget, rustyard, playforge, sanderling, arke, desktop,
        settings, bash, git,
    ];
    FONTS
        .into_iter()
        .chain(FONT_PACK)
        .chain([icons, mesa, lavapipe, dxvk, vkd3d, firmware])
        .chain(programs)
}

/// `coreutils.exe` and its license.
pub fn coreutils() -> [PathBuf; 2] {
    COREUTILS_FILES.map(|file| font_folder("coreutils").join(file))
}

/// `notepad0.exe`, its license and where its code comes from, which the GPL requires stating.
pub fn notepad() -> Result<([PathBuf; 2], String)> {
    let version = tool("notepad0")?.version;
    let files = NOTEPAD_FILES.map(|file| font_folder("notepad0").join(file));
    let origin = format!(
        "Notepad Zero {version}, , unchanged. It is free software, under the GPL, version 3 \
         or later (LICENSE.txt).\r\nIts source code: {NOTEPAD}/tree/v{version}\r\n"
    );
    Ok((files, origin))
}

/// `taskman.exe`, its license and where it comes from.
pub fn tasks() -> Result<([PathBuf; 2], String)> {
    let version = tool("taskman")?.version;
    let files = TASKS_FILES.map(|file| font_folder("taskman").join(file));
    let origin = format!(
        "TRusty Task Man {version}, , unchanged, under the MIT license (LICENSE.txt).\r\n\
         Its source code: {TASKS}/tree/v{version}\r\n"
    );
    Ok((files, origin))
}

/// `pinget.exe`, its license and where it comes from.
pub fn pinget() -> Result<([PathBuf; 2], String)> {
    let version = tool("pinget")?.version;
    let files = PINGET_FILES.map(|file| font_folder("pinget").join(file));
    let origin = format!(
        "Pinget {version}, , unchanged, under the MIT license (LICENSE.txt).\r\n\
         Its source code: {PINGET}/tree/v{version}\r\n"
    );
    Ok((files, origin))
}

/// A file of the firmware of a manufacturer, or its license.
pub struct Firmware {
    pub maker: &'static str,
    /// Without the folders it is in there, unless they are needed to tell it apart.
    pub name: &'static str,
    pub path: PathBuf,
    pub is_license: bool,
}

/// All of it, and where it comes from.
pub fn firmware() -> Result<(Vec<Firmware>, String)> {
    let version = tool(FIRMWARE_NAME)?.version;
    let folder = font_folder(FIRMWARE_NAME);
    if !font_is(&folder, FIRMWARE_NAME, &version) {
        let order = "cargo xtask components prepare";
        return Err(format!("{FIRMWARE_NAME} is not up to date: run «{order}»").into());
    }
    let files = FIRMWARE_FILES.map(|file| {
        // Those of Qualcomm are called the same for every chip: only their folder tells them apart.
        let name = match file.split_once('/') {
            Some(("ath10k" | "ath11k" | "ath12k", name)) => name,
            _ => file.rsplit('/').next().unwrap_or(file),
        };
        // They are called as each manufacturer has wanted.
        let license = file
            .strip_prefix("LICENSES/LICEN")
            .map(|of| match &of[3..] {
                "NXP" => "mrvl",
                "broadcom-bcm43xx" => "brcm",
                "QualcommAtheros-ath10k" => "ath10k",
                "iwlwifi-firmware" => "intel",
                "open-ath9k-htc-firmware" => "ath9k_htc",
                "ralink-a-mediatek-company-firmware" => "mediatek-old",
                "ralink-firmware.txt" => "ralink",
                "rtlwifi-firmware.txt" => "rtw88",
                maker => maker,
            });
        // Those of Ralink are not in any folder.
        let own = match file.split_once('/') {
            // They have a license of their own.
            Some((_, "mt7601u.bin" | "mt7662.bin" | "mt7662_rom_patch.bin")) => "mediatek-old",
            Some((_, "brcmfmac4373.bin")) => "cypress",
            Some((first, _)) => first,
            None => "ralink",
        };
        Firmware {
            maker: license.unwrap_or(own),
            name,
            path: folder.join(file),
            is_license: license.is_some(),
        }
    });
    let mut files = Vec::from(files);
    // One license is that of several folders, and each one has to have its own.
    for (from, to) in [
        ("ath10k", "ath11k"),
        ("ath10k", "ath12k"),
        ("rtw88", "rtw89"),
    ] {
        let one = files.iter().find(|one| one.is_license && one.maker == from);
        let path = one
            .ok_or("a license of the firmware is missing")?
            .path
            .clone();
        files.push(Firmware {
            maker: to,
            name: "LICENSE.txt",
            path,
            is_license: true,
        });
    }
    // None of them can be given without it.
    let has_license = |maker| {
        let mut all = files.iter();
        all.any(|one| one.is_license && one.maker == maker)
    };
    if let Some(one) = files.iter().find(|one| !has_license(one.maker)) {
        return Err(format!("the firmware of {} has no license", one.maker).into());
    }
    let origin = format!(
        "Firmware of the adapters, from each manufacturer, unchanged and only compressed. It is not \
         part of windrost nor under its license: that of each one is in its folder (LICENSE.txt).\r\n\
         Where it comes from: {FIRMWARE}/-/tree/{version}\r\n"
    );
    Ok((files, origin))
}

/// Of a repository that does not serve individual files, brings only the ones asked for.
fn save_from_git(folder: &Path, repository: &str, tag: &str, files: &[&str]) -> Result {
    let inner = folder.join("git");
    if !inner.exists() {
        fs::create_dir(&inner)?;
        output(Command::new("git").arg("init").arg("-q").arg(&inner))?;
    }
    let git = |arguments: &[&str]| -> Result<Vec<u8>> {
        let mut command = Command::new("git");
        let result = command.arg("-C").arg(&inner).args(arguments).output()?;
        if !result.status.success() {
            let error = String::from_utf8_lossy(&result.stderr);
            return Err(format!("git has failed:\n{error}").into());
        }
        // Exactly as it is: this is not text.
        Ok(result.stdout)
    };
    for (name, value) in [
        ("url", repository),
        ("promisor", "true"),
        ("partialclonefilter", "blob:none"),
    ] {
        git(&["config", &format!("remote.origin.{name}"), value])?;
    }
    let tag = format!("refs/tags/{tag}");
    git(&["fetch", "-q", "--depth", "1", "origin", &tag])?;
    for file in files {
        let target = folder.join(file);
        if let Some(inside) = target.parent() {
            fs::create_dir_all(inside)?;
        }
        fs::write(
            target,
            git(&["cat-file", "blob", &format!("FETCH_HEAD:{file}")])?,
        )?;
    }
    Ok(())
}

/// The latest of the versions that are named by their date.
fn latest_date(repository: &str) -> Result<String> {
    let tags = output(Command::new("git").args(["ls-remote", "--tags", "--refs", repository]))?;
    let names = tags.lines().filter_map(|line| line.rsplit('/').next());
    let is_date = |name: &&str| name.len() == 8 && name.bytes().all(|byte| byte.is_ascii_digit());
    let last = names.filter(is_date).max();
    Ok(last
        .ok_or_else(|| format!("{repository} has no versions"))?
        .into())
}

/// The icon font as published, and its license.
pub fn icons() -> [PathBuf; 2] {
    ICONS_FILES.map(|file| font_folder(ICONS_NAME).join(file))
}

/// The one of the texts of windows.
pub fn interface_font() -> PathBuf {
    font_folder("selawik").join("selawk.ttf")
}

/// The one of the console, and the one with the letters that the first one does not have.
pub fn fixed_font() -> PathBuf {
    font_folder("cousine").join("Cousine-Regular.ttf")
}

/// `rust-shell.exe`, its license and where it comes from.
pub fn desktop() -> Result<([PathBuf; 2], String)> {
    let (version, files) = built_here(DESKTOP_NAME, DESKTOP_FILES)?;
    let origin = format!(
        "RustShell, with changes for windrost, and under the MIT license (LICENSE.txt).\r\n\
         Its source code: {DESKTOP}/tree/{version}\r\n"
    );
    Ok((files, origin))
}

/// The settings window.
pub struct Settings {
    /// As it is published, which is how the manager writes it down.
    pub tag: String,
    pub program: PathBuf,
    pub license: PathBuf,
    /// Where its code comes from, which the GPL requires stating.
    pub origin: String,
    pub digest: String,
}

pub fn settings() -> Result<Settings> {
    let version = tool(SETTINGS_NAME)?.version;
    let [program, license] = SETTINGS_FILES.map(|file| font_folder(SETTINGS_NAME).join(file));
    let origin = format!(
        "Windrost Settings {version}. It is free software, under the GPL, version 3 or later \
         (LICENSE.txt).\r\nIts source code: {SETTINGS}/tree/v{version}\r\n"
    );
    Ok(Settings {
        tag: format!("v{version}"),
        program,
        license,
        origin,
        digest: digest(SETTINGS_NAME)?,
    })
}

/// `brush.exe`, which is the `bash` of windrost, its license and where it comes from.
pub fn bash() -> Result<([PathBuf; 2], String)> {
    let (version, files) = built_here(BASH, BASH_FILES)?;
    let origin = format!(
        "brush {version}, with changes for Windows and windrost, and under the MIT license \
         (LICENSE.txt).\r\nIts source code: {}\r\n{}",
        "https://github.com/reubeno/brush",
        changes(BASH)
    );
    Ok((files, origin))
}

/// `grit-git.exe`, which is the `git` of windrost, its license and where its code comes from, which
/// the GPL requires stating.
pub fn git() -> Result<([PathBuf; 2], String)> {
    let (version, files) = built_here(GIT, GIT_FILES)?;
    let origin = format!(
        "Grit {version}, a git written in Rust, with changes for Windows and windrost. It is free \
         software, under the GPL, version 2 (LICENSE.txt). It is not Git for Windows.\r\n\
         Its source code: {CRATES}/{GIT}/{GIT}-{0}.crate and {CRATES}/grit-lib/grit-lib-{0}.crate\
         \r\n{1}",
        official(&version),
        changes(GIT)
    );
    Ok((files, origin))
}

/// Where the changes to a program are, for its `ORIGEN.txt`.
fn changes(name: &str) -> String {
    format!(
        "The changes, and how it is built: https://github.com/dcapape/windrost/tree/main/\
         {CHANGED}/{name}\r\n"
    )
}

/// The version of its author, without the number of our changes.
fn official(version: &str) -> &str {
    version.split("-mios").next().unwrap_or(version)
}

/// The version and the files of a program that `prepare` builds.
fn built_here(name: &str, files: [&str; 2]) -> Result<(String, [PathBuf; 2])> {
    let version = tool(name)?.version;
    let folder = font_folder(name);
    if !font_is(&folder, name, &version) {
        let order = "cargo xtask components prepare";
        return Err(format!("{name} is not up to date: run «{order}»").into());
    }
    Ok((version, files.map(|file| folder.join(file))))
}

/// Downloads the code of a program and builds it in `folder`. `files` are the program and its
/// license.
fn build_source(folder: &Path, repository: &str, version: &str, files: [&str; 2]) -> Result {
    let archive = folder.join("source.zip");
    save(&format!("{repository}/archive/{version}.zip"), &archive)?;
    let source = empty(folder.join("source"))?;
    extract(&archive, &source)?;
    let inner = fs::read_dir(&source)?.next();
    let inner = inner
        .ok_or_else(|| format!("the source of {repository} is empty"))??
        .path();
    build_in(&inner, folder, repository, files)
}

/// Downloads from crates.io the code that the folder of `name` in `terceros` says, puts its changes
/// on it and builds it in `folder`.
fn build_changed(folder: &Path, name: &str, version: &str, files: [&str; 2]) -> Result {
    let ours = root().join(CHANGED).join(name);
    let list = fs::read_to_string(ours.join("SHA256SUMS"))?;
    let main = format!("{name}-{}.crate", official(version));
    if !list.lines().any(|line| line.ends_with(&main)) {
        let text = format!("the changes of {CHANGED}/{name} are not for its version {version}");
        return Err(text.into());
    }
    let source = empty(folder.join("source"))?;
    for file in list
        .lines()
        .filter_map(|line| line.split_whitespace().last())
    {
        let unknown = || format!("{file} has no version");
        let whole = file.strip_suffix(".crate").ok_or_else(unknown)?;
        let (library, _) = whole.rsplit_once('-').ok_or_else(unknown)?;
        let archive = folder.join(file);
        save(&format!("{CRATES}/{library}/{file}"), &archive)?;
        check_hash(&archive, &list, file)?;
        extract(&archive, &source)?;
        let patch = ours.join(format!("{library}.patch"));
        if patch.exists() {
            let mut git = Command::new("git");
            git.arg("-C").arg(source.join(whole));
            git.args(["apply", "--whitespace=nowarn"]).arg(&patch);
            // As if it were in no repository: otherwise it would look for the files in ours.
            git.env("GIT_CEILING_DIRECTORIES", &source);
            output(&mut git)?;
        }
    }
    for file in ["Cargo.toml", "Cargo.lock", files[1]] {
        fs::copy(ours.join(file), source.join(file))?;
    }
    build_in(&source, folder, name, files)
}

/// The folder, without what a previous attempt could have left.
fn empty(folder: PathBuf) -> Result<PathBuf> {
    if folder.exists() {
        fs::remove_dir_all(&folder)?;
    }
    fs::create_dir(&folder)?;
    Ok(folder)
}

/// Builds the code of `source` and leaves in `folder` the program and its license.
fn build_in(source: &Path, folder: &Path, name: &str, files: [&str; 2]) -> Result {
    let target = folder.join("built");
    let dlltool = format!("-Cdlltool={}", std::env::current_exe()?.display());
    let mut cargo = Command::new(env!("CARGO"));
    cargo
        .args(["build", "--release", "--locked", "--quiet"])
        .args(["--target", WINDOWS])
        .arg("--target-dir")
        .arg(&target)
        // The warnings are its author's.
        .env(
            "CARGO_ENCODED_RUSTFLAGS",
            format!("{dlltool}\x1F-Awarnings"),
        );
    if !cargo.current_dir(source).status()?.success() {
        return Err(format!("{name} cannot be built").into());
    }
    let program = target.join(WINDOWS).join("release").join(files[0]);
    fs::copy(program, folder.join(files[0]))?;
    fs::copy(source.join(files[1]), folder.join(files[1]))?;
    Ok(())
}

/// `rustyard.exe`, its license and where it comes from.
pub fn rustyard() -> Result<([PathBuf; 2], String)> {
    let version = tool("rustyard")?.version;
    let files = RUSTYARD_FILES.map(|file| font_folder("rustyard").join(file));
    let official = version.split('-').next().unwrap_or_default();
    let origin = format!(
        "Rustyard {version}, with changes for windrost, and under the MIT license (LICENSE.txt).\r\n\
         Its source code: {RUSTYARD_SOURCE}/tree/v{official}\r\n\
         The changes, and how it is built: {RUSTYARD}/tree/v{version}\r\n"
    );
    Ok((files, origin))
}

/// The media player.
pub struct Player {
    pub version: String,
    /// In the order of `PLAYFORGE_FILES`.
    pub files: [PathBuf; 10],
    pub origin: String,
    /// The SHA-256 of what was downloaded.
    pub digest: String,
}

pub fn playforge() -> Result<Player> {
    let version = tool("playforge")?.version;
    let files = PLAYFORGE_FILES.map(|file| font_folder("playforge").join(file));
    let origin = format!(
        "PlayForge {version}, unchanged, under the MIT license (LICENSE.txt).\r\n\
         Its source code: {PLAYFORGE}/tree/v{version}\r\n\
         libmpv-2.dll is a separate library, also unchanged, under the LGPL, version 2.1 or later \
         (LICENSE.libmpv.txt). It can be replaced by another one. NOTICE.txt says which version it is \
         and what it contains.\r\n\
         Its source code: {LIBMPV}\r\n"
    );
    Ok(Player {
        files,
        origin,
        digest: digest("playforge")?,
        version,
    })
}

/// Where a version of the media player is downloaded from.
pub fn playforge_archive(version: &str) -> String {
    format!("{PLAYFORGE}/releases/download/v{version}/PlayForge-{version}-portable-x64.zip")
}

/// The web browser.
pub struct Browser {
    /// As its author publishes it, which is how the manager writes it down.
    pub tag: String,
    /// In the order of `SANDERLING_FILES`.
    pub files: [PathBuf; 9],
    pub archive: String,
    pub digest: String,
}

pub fn sanderling() -> Result<Browser> {
    let version = tool("sanderling")?.version;
    Ok(Browser {
        tag: format!("v{version}"),
        files: SANDERLING_FILES.map(|file| font_folder("sanderling").join(file)),
        archive: sanderling_archive(&version),
        digest: digest("sanderling")?,
    })
}

fn sanderling_archive(version: &str) -> String {
    format!("sanderling-{version}-windows-x64.zip")
}

/// The file manager.
pub struct Explorer {
    /// As its author publishes it, which is how the manager writes it down.
    pub tag: String,
    /// In the order of `ARKE_FILES`.
    pub files: [PathBuf; 3],
    /// Where its code comes from, which the AGPL requires stating.
    pub origin: String,
    pub digest: String,
}

pub fn arke() -> Result<Explorer> {
    let version = tool("arke")?.version;
    let origin = format!(
        "Arke {version}, unchanged. It is free software, under the AGPL, version 3 (LICENSE.txt). \
         THIRD_PARTY_LICENSES.md has the licenses of what it contains.\r\n\
         Its source code: {ARKE}/tree/v{version}\r\n"
    );
    Ok(Explorer {
        tag: format!("v{version}"),
        files: ARKE_FILES.map(|file| font_folder("arke").join(file)),
        origin,
        digest: digest("arke")?,
    })
}

/// The SHA-256 of what a program was downloaded in, for whoever will update it inside windrost.
fn digest(name: &str) -> Result<String> {
    fs::read_to_string(font_folder(name).join(DIGEST))
        .map_err(|_| format!("missing {name}: run «cargo xtask components prepare»").into())
}

/// Some third-party DLLs for drawing in 3D.
pub struct Graphics {
    /// Its folder inside `C:\Windows`, with the license and the origin.
    pub folder: &'static str,
    pub libraries: Vec<PathBuf>,
    pub license: PathBuf,
    pub origin: String,
}

impl Graphics {
    /// The license is the last of the files.
    fn new(folder: &'static str, name: &str, files: &[&str], origin: String) -> Self {
        let mut libraries: Vec<_> = files.iter().map(|f| font_folder(name).join(f)).collect();
        let license = libraries.pop().expect("at least the license");
        Self {
            folder,
            libraries,
            license,
            origin,
        }
    }
}

fn mesa_origin(what: &str, version: &str) -> String {
    format!(
        "{what} {version}, , unchanged, under the MIT license, and with LLVM inside (LICENSE.txt).\r\n\
         Its source code: {MESA_SOURCE}/-/tree/mesa-{version}\r\n\
         Who built it, and how: {MESA}/releases/tag/{version}\r\n"
    )
}

/// Mesa's `opengl32.dll`.
pub fn mesa() -> Result<Graphics> {
    let origin = mesa_origin("Mesa", &tool("mesa")?.version);
    Ok(Graphics::new("Mesa", "mesa", &MESA_FILES, origin))
}

/// What draws with Vulkan: windrost's `vulkan-1.dll` uses it.
pub fn lavapipe() -> Result<Graphics> {
    let origin = mesa_origin("lavapipe, from Mesa", &tool("lavapipe")?.version);
    let files = &LAVAPIPE_FILES;
    Ok(Graphics::new("Lavapipe", "lavapipe", files, origin))
}

/// The Vulkan driver of the graphics card of virtual machines, also from Mesa. It is not published
/// anywhere: `.github/workflows/ci.yml` builds it with what there is in `mesa/`, and without it lavapipe is
/// used.
pub fn venus() -> Option<Graphics> {
    const FILES: [&str; 2] = ["vulkan_virtio.dll", "LICENSE.txt"];
    let has_all = FILES.iter().all(|f| font_folder("venus").join(f).exists());
    let origin = format!(
        "Venus, from Mesa, with the changes in the folder mesa/ of windrost, under the MIT license \
         (LICENSE.txt).\r\nIts source code: {MESA_SOURCE}\r\n"
    );
    has_all.then(|| Graphics::new("Venus", "venus", &FILES, origin))
}

/// The Vulkan driver of AMD cards, from Mesa too. `mesa/build.cmd` also builds it, and it is only of use
/// with the driver that `amdgpu/build.py` makes.
pub fn radv() -> Option<Graphics> {
    const FILES: [&str; 2] = ["vulkan_radeon.dll", "LICENSE.txt"];
    let has_all = FILES.iter().all(|f| font_folder("radv").join(f).exists());
    let origin = format!(
        "RADV, from Mesa, and libdrm, with the changes in the folder mesa/ of windrost, under the MIT \
         license (LICENSE.txt).\r\nTheir source code: {MESA_SOURCE} and \
         https://gitlab.freedesktop.org/mesa/libdrm\r\n"
    );
    has_all.then(|| Graphics::new("RADV", "radv", &FILES, origin))
}

/// The Direct3D DLLs.
pub fn dxvk() -> Result<Graphics> {
    let version = tool("dxvk")?.version;
    let origin = format!(
        "DXVK {version}, , unchanged, under the zlib license (LICENSE.txt).\r\n\
         Its source code: {DXVK}/tree/v{version}\r\n"
    );
    Ok(Graphics::new("DXVK", "dxvk", &DXVK_FILES, origin))
}

/// Those of Direct3D 12.
pub fn vkd3d() -> Result<Graphics> {
    let version = tool(VKD3D_NAME)?.version;
    let origin = format!(
        "vkd3d-proton {version}, unchanged. It is free software, under the LGPL, version 2.1 or \
         later (LICENSE.txt).\r\nIts source code: {VKD3D}/tree/v{version}\r\n\
         You can use another build of it: put its DLLs in this same place, or next to the \
         program.\r\n"
    );
    Ok(Graphics::new("Vkd3d", VKD3D_NAME, &VKD3D_FILES, origin))
}

fn font_folder(name: &str) -> PathBuf {
    root().join("third_party").join(name)
}

/// Those that carry the SHA-256 of their download, and the file it is in.
const WITH_DIGEST: [&str; 4] = ["playforge", "sanderling", "arke", SETTINGS_NAME];
const DIGEST: &str = "digest.txt";

/// A font is there if it has all its files and they are of that version.
fn font_is(folder: &Path, name: &str, version: &str) -> bool {
    let files = pinned_files().find(|font| font.0 == name);
    let installed = fs::read_to_string(folder.join(FONT_VERSION)).unwrap_or_default();
    installed.trim() == version
        && (!WITH_DIGEST.contains(&name) || folder.join(DIGEST).exists())
        && files.is_some_and(|font| font.1.iter().all(|file| folder.join(file).exists()))
}

/// The fonts themselves, without the licenses: name and path. They go to `C:\\Windows\\Fonts`.
pub fn font_files() -> Vec<(&'static str, PathBuf)> {
    let files = |&(name, files): &(&'static str, &'static [&'static str])| {
        let fonts = files.iter().filter(|file| file.ends_with(".ttf"));
        fonts.flat_map(move |&file| {
            let windows = WINDOWS_NAMES.iter().find(|(own, _)| *own == file);
            // The window font, which is small, keeps its own name too.
            let own = (windows.is_none() || name == "selawik").then_some(file);
            let names = own.into_iter().chain(windows.map(|(_, name)| *name));
            names.map(move |destination| (destination, font_folder(name).join(file)))
        })
    };
    FONTS.iter().flat_map(files).collect()
}

/// Those of the font pack, with the name they have on the disk, and the license of each one.
pub fn font_pack() -> impl Iterator<Item = (String, PathBuf)> {
    FONT_PACK.iter().flat_map(|&(name, files)| {
        files.iter().map(move |&file| {
            let windows = WINDOWS_NAMES.iter().find(|(own, _)| *own == file);
            let destination = match windows {
                Some((_, windows)) => windows.to_string(),
                None if file.ends_with(".txt") => format!(r"Licenses\{name}.txt"),
                None => file.into(),
            };
            (destination, font_folder(name).join(file))
        })
    })
}

// --- Versions ---

/// Compares versions per SemVer; a pre-release goes before the final one.
fn compare(a: &str, b: &str) -> Ordering {
    let split = |version: &str| {
        let version = version.split('+').next().unwrap_or_default().to_owned();
        let (numbers, previous) = match version.split_once('-') {
            Some((numbers, previous)) => (numbers.to_owned(), Some(previous.to_owned())),
            None => (version, None),
        };
        let numbers: Vec<u64> = numbers.split('.').map(|n| n.parse().unwrap_or(0)).collect();
        (numbers, previous)
    };
    let ((a, a_previous), (b, b_previous)) = (split(a), split(b));
    a.cmp(&b).then_with(|| match (a_previous, b_previous) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => compare_previous(&a, &b),
    })
}

fn compare_previous(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.split('.'), b.split('.'));
    loop {
        let order = match (a.next(), b.next()) {
            (None, None) => return Ordering::Equal,
            (None, _) => Ordering::Less,
            (_, None) => Ordering::Greater,
            (Some(a), Some(b)) => match (a.parse::<u64>(), b.parse::<u64>()) {
                (Ok(a), Ok(b)) => a.cmp(&b),
                (Ok(_), _) => Ordering::Less,
                (_, Ok(_)) => Ordering::Greater,
                _ => a.cmp(b),
            },
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

/// Where GitHub's own machines leave a token.
const TOKEN: &str = "GITHUB_TOKEN";

/// Per SemVer it should not break anything: same first non-zero number.
fn is_compatible(from: &str, to: &str) -> bool {
    let key = |version: &str| {
        let numbers = version.split(['-', '+']).next().unwrap_or_default();
        let numbers: Vec<u64> = numbers.split('.').map(|n| n.parse().unwrap_or(0)).collect();
        let first = numbers.iter().position(|&n| n != 0);
        numbers[..first.map_or(numbers.len(), |first| first + 1)].to_vec()
    };
    // A pre-release promises no compatibility with the next one.
    !from.contains('-') && key(from) == key(to)
}

fn fetch(url: &str) -> Result<String> {
    let mut command = Command::new("curl");
    command.args(["-sSfL", "-m", "30", "-A", "xtask/1.0"]);
    // GitHub answers few requests without a token from the machines that it lends, which share their
    // address. `curl` reads it by itself, so it is not among its arguments, where others would see it.
    if url.starts_with("https://api.github.com/") && std::env::var_os(TOKEN).is_some() {
        command.args(["--variable", &format!("%{TOKEN}")]);
        command.args([
            "--expand-header",
            &format!("Authorization: Bearer {{{{{TOKEN}}}}}"),
        ]);
    }
    output(command.arg(url))
}

/// Published versions of a library, without the yanked ones.
fn published(name: &str) -> Result<Vec<String>> {
    let folder = match name.len() {
        1 | 2 => name.len().to_string(),
        3 => format!("3/{}", &name[..1]),
        _ => format!("{}/{}", &name[..2], &name[2..4]),
    };
    let index = fetch(&format!("https://index.crates.io/{folder}/{name}"))?;
    let version = |line: &str| {
        let (_, rest) = line.split_once("\"vers\":\"")?;
        let yanked = line.contains("\"yanked\":true");
        let version = rest.split('"').next().unwrap_or_default();
        (!yanked).then(|| without_metadata(version).to_owned())
    };
    Ok(index.lines().filter_map(version).collect())
}

/// The newest one that stands in place of `current`. Pre-releases only
/// count if one is already in use.
fn newest(versions: &[String], current: &str, only_compatible: bool) -> Option<String> {
    let previous = current.contains('-');
    versions
        .iter()
        .filter(|version| previous || !version.contains('-'))
        .filter(|version| !only_compatible || is_compatible(current, version))
        .filter(|version| compare(version, current) == Ordering::Greater)
        .max_by(|a, b| compare(a, b))
        .cloned()
}

/// Tag of the latest version published in a GitHub repository.
fn latest_release(repository: &str) -> Result<String> {
    let page = format!("{repository}/releases/latest");
    let mut command = Command::new("curl");
    command.args([
        "-sSf",
        "-m",
        "30",
        "-A",
        "xtask/1.0",
        "-o",
        "-",
        "-I",
        &page,
    ]);
    let headers = output(&mut command)?;
    let version = headers.split_once("/releases/tag/").map(|(_, rest)| rest);
    let version = version.and_then(|rest| rest.split_whitespace().next());
    Ok(version
        .ok_or_else(|| format!("cannot find out the latest version of {repository}"))?
        .into())
}

/// The start of a branch's latest change, or of one of its folders.
fn latest_change(repository: &str, branch: &str) -> Result<String> {
    // This listing does not spend GitHub API hourly queries.
    let changes = fetch(&format!("{repository}/commits/{branch}.atom"))?;
    let change = changes.split_once("Commit/").map(|(_, rest)| rest);
    let change = change.and_then(|rest| rest.get(..12));
    let error = || format!("GitHub does not say the latest change of {repository}");
    Ok(change.ok_or_else(error)?.into())
}

/// Whether a font comes from the repository of Google Fonts.
fn is_of_google(name: &str) -> bool {
    ["cousine", "notosanssymbols", "notosanssymbols2"].contains(&name)
        || name != "gelasio" && FONT_PACK.iter().any(|font| font.0 == name)
}

/// Latest version of a tool or a font. Google's fonts, the desktop
/// and the icons, which publish no number, are the start of the latest change.
fn latest(name: &str) -> Result<String> {
    match name {
        "limine" => Ok(latest_release(LIMINE)?.trim_start_matches('v').into()),
        "selawik" => latest_release(SELAWIK),
        "coreutils" => latest_release(COREUTILS),
        "notepad0" => Ok(latest_release(NOTEPAD)?.trim_start_matches('v').into()),
        "taskman" => Ok(latest_release(TASKS)?.trim_start_matches('v').into()),
        "pinget" => Ok(latest_release(PINGET)?.trim_start_matches('v').into()),
        "rustyard" => Ok(latest_release(RUSTYARD)?.trim_start_matches('v').into()),
        "playforge" => Ok(latest_release(PLAYFORGE)?.trim_start_matches('v').into()),
        "sanderling" => Ok(latest_release(SANDERLING)?.trim_start_matches('v').into()),
        "arke" => Ok(latest_release(ARKE)?.trim_start_matches('v').into()),
        "mesa" | "lavapipe" => latest_release(MESA),
        VKD3D_NAME => Ok(latest_release(VKD3D)?.trim_start_matches('v').into()),
        "dxvk" => Ok(latest_release(DXVK)?.trim_start_matches('v').into()),
        "gelasio" => latest_change(GELASIO, "main/fonts/ttf"),
        name if is_of_google(name) => latest_change(GOOGLE_FONTS, &format!("main/ofl/{name}")),
        "arimo" | "tinos" => {
            latest_change(&format!("{GOOGLE_FONTS_SOURCES}/{name}"), "main/fonts/ttf")
        }
        DESKTOP_NAME => latest_change(DESKTOP, DESKTOP_BRANCH),
        SETTINGS_NAME => Ok(latest_release(SETTINGS)?.trim_start_matches('v').into()),
        BASH | GIT => {
            let current = tool(name)?.version;
            let next = newest(&published(name)?, official(&current), false);
            Ok(next.unwrap_or(current))
        }
        FIRMWARE_NAME => latest_date(FIRMWARE),
        ICONS_NAME => latest_change(ICONS, &format!("main/fonts/{}", ICONS_FILES[0])),
        _ => Err(format!("do not know how to look up versions of {name}").into()),
    }
}

fn news() -> Result {
    let libraries = libraries()?;
    let (limine, fonts, rust, found) = thread::scope(|s| {
        let limine = s.spawn(|| latest("limine").map_err(|e| e.to_string()));
        let fonts: Vec<_> = pinned_files()
            .map(|(name, _)| s.spawn(move || latest(name).map_err(|e| e.to_string())))
            .collect();
        let rust = s.spawn(|| {
            let mut command = Command::new("rustup");
            command.arg("check");
            // It ends with another code when there are news.
            let text = command.output().map_err(|e| e.to_string())?.stdout;
            Ok::<_, String>(String::from_utf8_lossy(&text).into_owned())
        });
        let queries: Vec<_> = libraries
            .iter()
            .map(|library| s.spawn(|| published(&library.name).map_err(|e| e.to_string())))
            .collect();
        let found: Vec<_> = queries.into_iter().map(|q| q.join().unwrap()).collect();
        let fonts: Vec<_> = fonts.into_iter().map(|q| q.join().unwrap()).collect();
        (limine.join().unwrap(), fonts, rust.join().unwrap(), found)
    });

    let current = tool("limine")?.version;
    match limine {
        Ok(last) if compare(&last, &current) == Ordering::Greater => {
            let big = if is_compatible(&current, &last) {
                ""
            } else {
                BIG_CHANGE
            };
            println!("limine: {current} -> {last}{big}");
        }
        Ok(_) => println!("limine: {current}, up to date"),
        Err(error) => println!("limine: {error}"),
    }
    for ((name, _), last) in pinned_files().zip(fonts) {
        let current = tool(name)?.version;
        match last {
            Ok(last) if last != current => println!("{name}: {current} -> {last}"),
            Ok(_) => println!("{name}: {current}, up to date"),
            Err(error) => println!("{name}: {error}"),
        }
    }
    let used = tool("rust")?.version;
    let rust = rust.unwrap_or_else(|error| error);
    match rust.lines().find(|line| line.starts_with("stable-")) {
        Some(line) => {
            let (_, state) = line.split_once(" - ").unwrap_or(("", line));
            println!("rust: the inventory says {used}; rustup: {state}");
        }
        None => println!("rust: {used}; rustup does not answer"),
    }
    for (library, versions) in libraries.iter().zip(found) {
        let (name, current) = (&library.name, &library.version);
        match versions {
            Err(error) => println!("{name}: {error}"),
            Ok(versions) => match (
                newest(&versions, current, true),
                newest(&versions, current, false),
            ) {
                (None, None) => println!("{name}: {current}, up to date"),
                (Some(near), far) if far.as_ref() == Some(&near) => {
                    println!("{name}: {current} -> {near}");
                }
                (near, Some(far)) => {
                    let near = near.map_or(String::new(), |near| format!("{near}, or "));
                    println!("{name}: {current} -> {near}{far}{BIG_CHANGE}");
                }
                (Some(_), None) => unreachable!("a compatible one is also the newest"),
            },
        }
    }

    // `cargo update` does not touch the pinned ones: these are the ones they pull in.
    let mut command = Command::new(env!("CARGO"));
    command.current_dir(root()).args(["update", "--dry-run"]);
    let changes = String::from_utf8_lossy(&command.output()?.stderr).into_owned();
    let changes: Vec<_> = changes
        .lines()
        .filter(|line| line.contains(" -> "))
        .map(str::trim)
        .collect();
    println!("Indirect libraries with a new version: {}", changes.len());
    changes.iter().for_each(|change| println!("  {change}"));
    println!("Apps are checked from windrost, with \"gestor outdated\".");
    Ok(())
}

const BIG_CHANGE: &str = " (big change: may require touching code)";

// --- Updating ---

/// Files that change when updating, so it can be undone.
struct Backup(Vec<(PathBuf, Vec<u8>)>);

impl Backup {
    fn new() -> Result<Self> {
        let names = ["Cargo.toml", "Cargo.lock", INVENTORY, REPORT];
        let limine = LIMINE_FILES.map(|name| format!("third_party/limine/{name}"));
        let fonts = FONTS.iter().chain(&FONT_PACK);
        let fonts = fonts.flat_map(|(name, files)| {
            let files = files.iter().chain([&FONT_VERSION]);
            files.map(move |file| format!("third_party/{name}/{file}"))
        });
        let names = names.map(str::to_owned).into_iter();
        let names = names.chain(limine).chain(fonts);
        let save = |name: String| {
            let path = root().join(name);
            Ok((path.clone(), read(&path)?))
        };
        names.map(save).collect::<Result<_>>().map(Self)
    }

    fn restore(&self) -> Result {
        for (path, data) in &self.0 {
            fs::write(path, data)?;
        }
        Ok(())
    }
}

/// Makes a change and runs all the tests. If anything fails, it undoes it.
fn attempt(change: impl FnOnce() -> Result) -> Result {
    let backup = Backup::new()?;
    let result = change().and_then(|()| {
        fs::write(root().join(REPORT), report()?)?;
        crate::test(&[])
    });
    if let Err(error) = result {
        backup.restore()?;
        return Err(
            format!("{error}\nThe change is not accepted: everything stays as it was").into(),
        );
    }
    println!("Change accepted. Review it with \"git diff\" before committing it.");
    Ok(())
}

fn set_pin(name: &str, from: &str, to: &str) -> Result {
    let path = root().join("Cargo.toml");
    let manifest = text("Cargo.toml")?.replace('\r', "");
    let old = format!("{}{from}\"", pin(name));
    let new = format!("{}{to}\"", pin(name));
    println!("{name}: {from} -> {to}");
    Ok(fs::write(path, manifest.replacen(&old, &new, 1))?)
}

fn cargo_update(args: &[&str]) -> Result {
    let mut command = Command::new(env!("CARGO"));
    output(command.arg("update").args(args)).map(drop)
}

fn update(name: &str, version: Option<&str>) -> Result {
    if name == "limine" || pinned_files().any(|font| font.0 == name) {
        let version = match version {
            Some(version) => version.to_owned(),
            None => latest(name)?,
        };
        return update_download(name, &version);
    }
    if name == "rust" {
        let text = "Rust belongs to the whole team: update it with \"rustup update stable\", run \
                    \"cargo xtask test\" and change the version in components.txt";
        return Err(text.into());
    }
    let libraries = libraries()?;
    let library = libraries.iter().find(|library| library.name == name);
    let library = library.ok_or_else(|| format!("{name} is not in {INVENTORY}"))?;
    let current = &library.version;
    let versions = published(name)?;
    let next = match version {
        Some(version) if versions.iter().any(|known| known == version) => version.to_owned(),
        Some(version) => return Err(format!("{name} has no version {version}").into()),
        None => match newest(&versions, current, false) {
            Some(next) => next,
            None => {
                println!("{name}: {current}, up to date");
                return Ok(());
            }
        },
    };
    if next == *current {
        println!("{name}: already is {current}");
        return Ok(());
    }
    attempt(|| {
        set_pin(name, current, &next)?;
        // Only change what that version needs.
        cargo_update(&["--workspace"])
    })
}

fn update_compatible() -> Result {
    let mut changes = Vec::new();
    for Library { name, version, .. } in libraries()? {
        if let Some(next) = newest(&published(&name)?, &version, true) {
            changes.push((name, version, next));
        }
    }
    attempt(|| {
        for (name, from, to) in &changes {
            set_pin(name, from, to)?;
        }
        cargo_update(&[])
    })
}

/// Puts the inventory versions of Limine, the fonts and the
/// third-party programs into `third_party`, if not already there.
fn prepare() -> Result {
    for name in ["limine"]
        .into_iter()
        .chain(pinned_files().map(|font| font.0))
    {
        let version = tool(name)?.version;
        let folder = root().join("third_party").join(name);
        let ready = match name {
            "limine" => {
                let has = |file: &&str| folder.join(file).exists();
                LIMINE_FILES.iter().all(has) && limine_is(&folder, &version)?
            }
            _ => font_is(&folder, name, &version),
        };
        if ready {
            println!("{name}: {version} is already there");
            continue;
        }
        println!("{name}: downloading {version}");
        install(name, &download(name, &version)?)?;
    }
    Ok(())
}

/// Copies what `download` fetched into `third_party`.
fn install(name: &str, from: &Path) -> Result {
    let folder = root().join("third_party").join(name);
    fs::create_dir_all(&folder)?;
    let font = pinned_files().find(|font| font.0 == name);
    let files = font.map_or(&LIMINE_FILES[..], |font| font.1);
    if WITH_DIGEST.contains(&name) {
        fs::write(folder.join(DIGEST), read(&from.join(DIGEST))?)?;
    }
    // The version, last: if anything fails before, it is downloaded again.
    for file in files.iter().chain(font.map(|_| &FONT_VERSION)) {
        let target = folder.join(file);
        if let Some(inside) = target.parent() {
            fs::create_dir_all(inside)?;
        }
        fs::write(target, read(&from.join(file))?)?;
    }
    Ok(())
}

fn update_download(name: &str, version: &str) -> Result {
    let current = tool(name)?.version;
    if version == current {
        println!("{name}: already is {current}");
        return Ok(());
    }
    println!("{name}: {current} -> {version}");
    let folder = download(name, version)?;
    attempt(|| {
        install(name, &folder)?;
        let old = format!("{name} | {current} |");
        let inventory = text(INVENTORY)?;
        if !inventory.contains(&old) {
            return Err(format!("cannot find \"{old}\" in {INVENTORY}").into());
        }
        let inventory = inventory.replacen(&old, &format!("{name} | {version} |"), 1);
        Ok(fs::write(root().join(INVENTORY), inventory)?)
    })
}

/// Downloads a version and returns the folder holding its files.
fn download(name: &str, version: &str) -> Result<PathBuf> {
    let valid = |c: char| c.is_ascii_alphanumeric() || ".-".contains(c);
    if version.is_empty() || !version.chars().all(valid) {
        return Err(format!("invalid version of {name}").into());
    }
    let folder = root().join("target").join(format!("{name}-{version}"));
    fs::create_dir_all(&folder)?;
    match name {
        "limine" => {
            let url = format!("{LIMINE}/releases/download/v{version}/limine-binary.zip");
            save(&url, &folder.join("limine-binary.zip"))?;
            extract(&folder.join("limine-binary.zip"), &folder)?;
            let inner = folder.join("limine-binary");
            let folder = if inner.is_dir() { inner } else { folder };
            if !limine_is(&folder, version)? {
                return Err(format!("what was downloaded is not Limine {version}").into());
            }
            return Ok(folder);
        }
        "selawik" => {
            let archive = folder.join("Selawik_Release.zip");
            let url = format!("{SELAWIK}/releases/download/{version}/Selawik_Release.zip");
            save(&url, &archive)?;
            extract(&archive, &folder)?;
            // The ZIP carries no license.
            let url = format!("{RAW}/microsoft/Selawik/{version}/LICENSE.txt");
            save(&url, &folder.join("LICENSE.txt"))?;
        }
        "mesa" | "lavapipe" => {
            let (kind, library) = match name {
                "mesa" => ("llvmpipe", MESA_FILES[0]),
                _ => ("lavapipe", LAVAPIPE_FILES[0]),
            };
            let file = format!("mesa-{kind}-x64-{version}.7z");
            let archive = folder.join(&file);
            save(
                &format!("{MESA}/releases/download/{version}/{file}"),
                &archive,
            )?;
            check_published(&archive, MESA, version, &file)?;
            extract_only(&archive, &folder, &[library])?;
            // It carries no licenses: Mesa's, and LLVM's, which goes inside the DLL.
            let mesa = fetch(&format!("{MESA_SOURCE}/-/raw/mesa-{version}/licenses/MIT"))?;
            let llvm = fetch(&format!("{RAW}/llvm/llvm-project/main/llvm/LICENSE.TXT"))?;
            let license = format!("Mesa\n====\n\n{mesa}\n\nLLVM\n====\n\n{llvm}");
            fs::write(folder.join("LICENSE.txt"), license)?;
            fs::remove_file(&archive)?;
        }
        "dxvk" => {
            let tag = format!("v{version}");
            let file = format!("dxvk-{version}.tar.gz");
            let archive = folder.join(&file);
            save(&format!("{DXVK}/releases/download/{tag}/{file}"), &archive)?;
            check_published(&archive, DXVK, &tag, &file)?;
            let [libraries @ .., license] = &DXVK_FILES;
            let inner = format!("dxvk-{version}/x64");
            for library in libraries {
                extract_only(&archive, &folder, &[&format!("{inner}/{library}")])?;
                fs::rename(folder.join(&inner).join(library), folder.join(library))?;
            }
            // It carries no licenses: its own, and those of the two libraries inside.
            let mut text = String::new();
            for (title, place) in [
                ("DXVK", format!("dxvk/{tag}")),
                ("dxbc-spirv", "dxbc-spirv/main".into()),
                ("libdisplay-info", "libdisplay-info/dxvk".into()),
            ] {
                let license = fetch(&format!("{RAW}/doitsujin/{place}/LICENSE"))?;
                writeln!(text, "{title}\n====\n\n{license}\n")?;
            }
            fs::write(folder.join(license), text)?;
            fs::remove_file(&archive)?;
        }
        VKD3D_NAME => {
            let tag = format!("v{version}");
            let inner = format!("vkd3d-proton-{version}");
            let file = format!("{inner}.tar.zst");
            let archive = folder.join(&file);
            save(&format!("{VKD3D}/releases/download/{tag}/{file}"), &archive)?;
            check_published(&archive, VKD3D, &tag, &file)?;
            let [libraries @ .., license] = &VKD3D_FILES;
            let inner = format!("{inner}/x64");
            for library in libraries {
                extract_only(&archive, &folder, &[&format!("{inner}/{library}")])?;
                fs::rename(folder.join(&inner).join(library), folder.join(library))?;
            }
            // It carries no licenses: its own, and those of the two libraries inside.
            let mut text = String::new();
            for (title, place) in [
                (
                    "vkd3d-proton",
                    format!("HansKristian-Work/vkd3d-proton/{tag}/COPYING"),
                ),
                (
                    "LGPL 2.1",
                    format!("HansKristian-Work/vkd3d-proton/{tag}/LICENSE"),
                ),
                (
                    "dxil-spirv",
                    "HansKristian-Work/dxil-spirv/master/LICENSE.MIT".into(),
                ),
                ("dxbc-spirv", "doitsujin/dxbc-spirv/main/LICENSE".into()),
            ] {
                let license = fetch(&format!("{RAW}/{place}"))?;
                writeln!(text, "{title}\n====\n\n{license}\n")?;
            }
            fs::write(folder.join(license), text)?;
            fs::remove_file(&archive)?;
        }
        "coreutils" => {
            let inner = format!("coreutils-{version}-x86_64-pc-windows-msvc");
            let file = format!("{inner}.zip");
            let archive = folder.join(&file);
            save(
                &format!("{COREUTILS}/releases/download/{version}/{file}"),
                &archive,
            )?;
            check_published(&archive, COREUTILS, version, &file)?;
            // It also brings each command separately, and they take ten times more room.
            let files = COREUTILS_FILES.map(|name| format!("{inner}/{name}"));
            extract_only(&archive, &folder, &files.each_ref().map(String::as_str))?;
            for name in COREUTILS_FILES {
                fs::rename(folder.join(&inner).join(name), folder.join(name))?;
            }
        }
        "notepad0" => {
            let file = format!("notepad0-{version}-portable.zip");
            let archive = folder.join(&file);
            let tag = format!("v{version}");
            save(
                &format!("{NOTEPAD}/releases/download/{tag}/{file}"),
                &archive,
            )?;
            check_published(&archive, NOTEPAD, &tag, &file)?;
            extract_only(&archive, &folder, &NOTEPAD_FILES)?;
        }
        "taskman" => {
            let tag = format!("v{version}");
            let file = format!("taskman-{tag}-windows-x86_64.zip");
            let archive = folder.join(&file);
            save(&format!("{TASKS}/releases/download/{tag}/{file}"), &archive)?;
            check_published(&archive, TASKS, &tag, &file)?;
            // It also carries its service, which windrost cannot have, and no license.
            extract_only(&archive, &folder, &TASKS_FILES[..1])?;
            let url = format!("{RAW}/aufkrawall/taskman/{tag}/LICENSE");
            save(&url, &folder.join(TASKS_FILES[1]))?;
        }
        "pinget" => {
            let tag = format!("v{version}");
            let file = "pinget-windows-x64.zip";
            let archive = folder.join(file);
            save(
                &format!("{PINGET}/releases/download/{tag}/{file}"),
                &archive,
            )?;
            check_published(&archive, PINGET, &tag, file)?;
            // It carries no license.
            extract_only(&archive, &folder, &PINGET_FILES[..1])?;
            let url = format!("{RAW}/Devolutions/pinget/{tag}/LICENSE");
            save(&url, &folder.join(PINGET_FILES[1]))?;
        }
        FIRMWARE_NAME => save_from_git(&folder, FIRMWARE, version, &FIRMWARE_FILES)?,
        DESKTOP_NAME => build_source(&folder, DESKTOP, version, DESKTOP_FILES)?,
        SETTINGS_NAME => {
            let tag = format!("v{version}");
            for file in SETTINGS_FILES {
                let path = folder.join(file);
                save(&format!("{SETTINGS}/releases/download/{tag}/{file}"), &path)?;
                check_published(&path, SETTINGS, &tag, file)?;
            }
            // The program itself is what is downloaded.
            fs::write(folder.join(DIGEST), hash(&folder.join(SETTINGS_FILES[0]))?)?;
        }
        BASH => build_changed(&folder, BASH, version, BASH_FILES)?,
        GIT => build_changed(&folder, GIT, version, GIT_FILES)?,
        ICONS_NAME => {
            for (inner, file) in [("fonts/", ICONS_FILES[0]), ("", ICONS_FILES[1])] {
                let url = format!("{RAW}/microsoft/fluentui-system-icons/{version}/{inner}{file}");
                save(&url, &folder.join(file))?;
            }
        }
        "rustyard" => {
            let tag = format!("v{version}");
            let inner = format!("rustyard-{tag}-x86_64-pc-windows-msvc");
            let file = format!("{inner}.zip");
            let archive = folder.join(&file);
            save(
                &format!("{RUSTYARD}/releases/download/{tag}/{file}"),
                &archive,
            )?;
            check_published(&archive, RUSTYARD, &tag, &file)?;
            let files = RUSTYARD_FILES.map(|name| format!("{inner}/{name}"));
            extract_only(&archive, &folder, &files.each_ref().map(String::as_str))?;
            for name in RUSTYARD_FILES {
                fs::rename(folder.join(&inner).join(name), folder.join(name))?;
            }
        }
        "playforge" => {
            let tag = format!("v{version}");
            let file = format!("PlayForge-{version}-portable-x64.zip");
            let archive = folder.join(&file);
            save(&playforge_archive(version), &archive)?;
            check_published(&archive, PLAYFORGE, &tag, &file)?;
            fs::write(folder.join(DIGEST), hash(&archive)?)?;
            // Without `PlayForge.portable`, each user has their own settings.
            extract_only(&archive, &folder, &PLAYFORGE_FILES)?;
        }
        "sanderling" => {
            let tag = format!("v{version}");
            let file = sanderling_archive(version);
            let archive = folder.join(&file);
            save(
                &format!("{SANDERLING}/releases/download/{tag}/{file}"),
                &archive,
            )?;
            check_published(&archive, SANDERLING, &tag, &file)?;
            fs::write(folder.join(DIGEST), hash(&archive)?)?;
            extract_only(&archive, &folder, &SANDERLING_FILES)?;
        }
        "gelasio" => {
            for (_, files) in FONT_PACK.iter().filter(|font| font.0 == name) {
                for file in *files {
                    let inner = if file.ends_with(".ttf") {
                        "fonts/ttf/"
                    } else {
                        ""
                    };
                    let url = format!("{RAW}/googlefonts/Gelasio/{version}/{inner}{file}");
                    save(&url, &folder.join(file))?;
                }
            }
        }
        "arke" => {
            let tag = format!("v{version}");
            let [published @ .., license] = &ARKE_FILES;
            for file in published {
                let path = folder.join(file);
                save(&format!("{ARKE}/releases/download/{tag}/{file}"), &path)?;
                check_published(&path, ARKE, &tag, file)?;
            }
            // The program itself is what is downloaded.
            fs::write(folder.join(DIGEST), hash(&folder.join(ARKE_FILES[0]))?)?;
            let url = format!("{RAW}/Koimsurai/Arke/{tag}/{license}");
            save(&url, &folder.join(license))?;
        }
        name if is_of_google(name) => {
            let fonts = FONTS.iter().chain(&FONT_PACK);
            for (_, files) in fonts.filter(|font| font.0 == name) {
                for file in *files {
                    let file_name = file.replace('[', "%5B").replace(']', "%5D");
                    let url = format!("{RAW}/google/fonts/{version}/ofl/{name}/{file_name}");
                    save(&url, &folder.join(file))?;
                }
            }
        }
        "arimo" | "tinos" => {
            for (_, files) in FONTS.iter().filter(|font| font.0 == name) {
                for file in *files {
                    let inner = if file.ends_with(".ttf") {
                        "fonts/ttf/"
                    } else {
                        ""
                    };
                    let url = format!("{RAW}/googlefonts/{name}/{version}/{inner}{file}");
                    save(&url, &folder.join(file))?;
                }
            }
        }
        _ => return Err(format!("do not know how to download {name}").into()),
    }
    fs::write(folder.join(FONT_VERSION), version)?;
    Ok(folder)
}

fn save(url: &str, path: &Path) -> Result {
    let mut command = Command::new("curl");
    command.args(["-sSfL", "-m", "300", "-A", "xtask/1.0", "-o"]);
    output(command.arg(path).arg(url)).map(drop)
}

/// Checks a file against the SHA-256 GitHub gives, which is only on the
/// version's page.
fn check_published(path: &Path, repository: &str, tag: &str, file: &str) -> Result {
    let api = repository.replace("github.com", "api.github.com/repos");
    let release = fetch(&format!("{api}/releases/tags/{tag}"))?;
    let asset = release.split_once(&format!("\"{file}\""));
    let digest = asset.and_then(|(_, rest)| rest.split_once("\"sha256:"));
    let digest = digest.and_then(|(_, rest)| rest.get(..64));
    let digest = digest.ok_or_else(|| format!("the SHA-256 of {file} is not published"))?;
    check_hash(path, &format!("{digest}  {file}"), file)
}

/// Checks a file against a list of SHA-256 hashes, in `sha256sum` format.
fn check_hash(path: &Path, list: &str, name: &str) -> Result {
    let expected = list
        .lines()
        .filter_map(|line| line.split_once(' '))
        .find(|(_, file)| file.trim_start_matches([' ', '*']) == name)
        .map(|(hash, _)| hash)
        .ok_or_else(|| format!("the SHA-256 of {name} is not published"))?;
    if !hash(path)?.eq_ignore_ascii_case(expected) {
        return Err(format!("{name} does not match its SHA-256").into());
    }
    Ok(())
}

pub fn hash(path: &Path) -> Result<String> {
    let mut command = Command::new("certutil");
    let text = output(command.arg("-hashfile").arg(path).arg("SHA256"))?;
    let is_hash = |line: &&str| line.len() == 64 && line.bytes().all(|b| b.is_ascii_hexdigit());
    let found = text.lines().map(str::trim).find(is_hash);
    Ok(found.ok_or("certutil gives no SHA-256")?.to_lowercase())
}

/// Windows' `tar` also works with ZIPs; Git's does not.
fn tar() -> Command {
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    Command::new(Path::new(&system).join(r"System32\tar.exe"))
}

/// Puts in a ZIP what a folder has inside.
pub fn pack(folder: &Path, archive: &Path) -> Result {
    let mut command = tar();
    command.args(["-a", "-c", "-f"]).arg(archive);
    command.arg("-C").arg(folder).arg(".");
    output(&mut command).map(drop)
}

fn extract(archive: &Path, folder: &Path) -> Result {
    extract_only(archive, folder, &[])
}

/// Extracts from an archive only what is asked for, or everything if nothing is.
fn extract_only(archive: &Path, folder: &Path, files: &[&str]) -> Result {
    let mut command = tar();
    command
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(folder)
        .args(files);
    output(&mut command).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_ordered() {
        let sorted = [
            "0.1.0-alpha",
            "0.1.0-pre.0",
            "0.1.0-pre.2",
            "0.1.0-pre.10",
            "0.1.0",
            "0.9.9",
            "0.10.0",
            "1.0.0",
            "1.0.12",
            "1.2.0",
        ];
        for pair in sorted.windows(2) {
            assert_eq!(compare(pair[0], pair[1]), Ordering::Less, "{pair:?}");
        }
        assert_eq!(compare("1.0.0+a", "1.0.0+b"), Ordering::Equal);
    }

    #[test]
    fn compatibility() {
        assert!(is_compatible("1.0.12", "1.4.0"));
        assert!(is_compatible("0.23.49", "0.23.60"));
        assert!(!is_compatible("0.23.49", "0.24.0"));
        assert!(!is_compatible("1.9.0", "2.0.0"));
        assert!(!is_compatible("0.1.0-pre.0", "0.1.0-pre.1"));
    }

    #[test]
    fn newest_version() {
        let versions = ["0.23.1", "0.23.9", "0.24.0", "0.25.0-dev.1"].map(str::to_owned);
        assert_eq!(newest(&versions, "0.23.1", true).as_deref(), Some("0.23.9"));
        assert_eq!(
            newest(&versions, "0.23.1", false).as_deref(),
            Some("0.24.0")
        );
        assert_eq!(newest(&versions, "0.24.0", false), None);
        let previous = newest(&versions, "0.24.0-dev.0", false);
        assert_eq!(previous.as_deref(), Some("0.25.0-dev.1"));
    }

    #[test]
    fn catalog_is_complete() {
        let apps: Vec<_> = catalog::apps().collect();
        let lines = include_str!("../../usuario/gestor/catalog.txt").lines();
        let count = lines.filter(|line| line.contains(" | ") && !line.starts_with('#'));
        assert_eq!(apps.len(), count.count(), "there are incomplete lines");
        let ids: BTreeSet<_> = apps.iter().map(|app| app.id).collect();
        assert_eq!(ids.len(), apps.len(), "there are repeated names");
        for app in &apps {
            assert_eq!(app.repository.split('/').count(), 2, "{}", app.id);
            assert!(
                !app.license.is_empty() && !app.purpose.is_empty(),
                "{}",
                app.id
            );
        }
        assert_eq!(catalog::find("RG").map(|app| app.id), Some("ripgrep"));
    }

    fn chosen(id: &str, names: &[&str]) -> Option<String> {
        let app = catalog::find(id).unwrap();
        let index = catalog::choose(&app, names.iter().copied())?;
        Some(names[index].into())
    }

    /// Of the settings, the program and not its checksum, with the name that it has in windrost.
    #[test]
    fn settings_are_an_app() {
        let names = [
            "LICENSE",
            "windrost-settings.exe.sha256",
            "windrost-settings.exe",
        ];
        let file = chosen("configuracion", &names);
        assert_eq!(file.as_deref(), Some("windrost-settings.exe"));
        let app = catalog::find("configuracion").unwrap();
        assert_eq!(app.program, Ok("configuracion.exe"));
        assert!(SETTINGS.ends_with(app.repository));
    }

    /// What `gestor` keeps of the list of Rustyard, with one app of each kind.
    #[test]
    fn list_of_rustyard_is_understood() {
        const APP: &str = r#"{"manifest": {"name": "ID", "id": "ID",
            "repository": "https://github.com/REPO", "category": "terminal"MANIFEST},
            "meta": {"description": "Does\tthings", "license": "MIT", "latest_version": "v1.2",
            "released_at": "2026-12-01T00:00:00Z", "platforms": ["windows"]META,
            "assets": [{"name": "FILE", "url": "https://github.com/REPO/FILE", "size": 7,
            "digest": "sha256:ab"}]}}"#;
        let app = |id: &str, repository: &str, file: &str, manifest: &str, meta: &str| {
            APP.replace("MANIFEST", manifest)
                .replace("META", meta)
                .replace("REPO", repository)
                .replace("FILE", file)
                .replace("ID", id)
        };
        let portable = "tool-x86_64-pc-windows-msvc.zip";
        let new = r#", "new_project": true"#;
        let named = r#", "binaries": ["tl"]"#;
        let pattern =
            r#", "install": {"windows": {"type": "exe", "asset_pattern": "tool-*-setup.exe"}}"#;
        let list = [
            app("tool", "someone/tool", portable, named, new),
            app(
                "windowed",
                "someone/windowed",
                "tool-1-setup.exe",
                pattern,
                "",
            ),
            app("rg", "burntsushi/RIPGREP", portable, "", ""),
            app(
                "nice-browser",
                "sanderlingbrowser/sanderling",
                portable,
                "",
                "",
            ),
            app("shell", "Alttrest/RustShell", portable, "", ""),
            app("bin", "someone/bin", portable, "", ""),
            app(
                "elsewhere",
                "../elsewhere/x",
                portable,
                r#", "binaries": ["..\\x"]"#,
                "",
            ),
        ]
        .join(",");
        let list = format!(
            r#"{{"schema": 1, "generated_at": "2026-12-31T00:00:00Z", "apps": [{list}],
            "blocked": [{{"app": "bad", "reason": "Steals", "date": "2026-12-01"}},
            {{"app": "tool", "versions": ["v1.1"], "reason": "Broken", "date": "2026-12-01"}}]}}"#
        );
        let summary: &'static str = rustyard::summary(&list).unwrap().leak();
        assert_eq!(rustyard::date(summary), Some("2026-12-31T00:00:00Z"));
        let ids: Vec<_> = rustyard::apps(summary).map(|app| app.id).collect();
        assert_eq!(ids, ["tool", "windowed"]);
        let find = |name| rustyard::find(summary, name);
        let tool = find("TL").unwrap();
        let listed = tool.listed.unwrap();
        assert_eq!((tool.id, tool.program), ("tool", Ok("tl.exe")));
        assert_eq!((tool.purpose, listed.version), ("Does things", "v1.2"));
        assert_eq!((listed.size, listed.hash), (7, Some("ab")));
        assert!(listed.is_named && listed.is_new);
        assert_eq!(
            find("windowed").unwrap().program,
            Err("solo trae instalador")
        );
        // Those of the catalog win, and those we have changed are never the originals.
        assert_eq!(find("rg").unwrap().repository, "BurntSushi/ripgrep");
        let browser = find("nice-browser").unwrap();
        assert_eq!(browser.repository, "dcapape/sanderling");
        assert!(find("shell").is_none());
        assert_eq!(rustyard::withdrawn(summary, "bad", None), Some("Steals"));
        assert_eq!(rustyard::withdrawn(summary, "tool", None), None);
        let version = Some("v1.1");
        assert_eq!(
            rustyard::withdrawn(summary, "tool", version),
            Some("Broken")
        );
        assert!(rustyard::summary("{}").is_none());
    }

    #[test]
    fn right_program_is_chosen() {
        let choose = |pattern: &str, names: &[&'static str]| {
            rustyard::choose(pattern, names.iter().copied()).map(|index| names[index])
        };
        let names = [
            "app-aarch64-pc-windows-msvc.zip",
            "app-x86_64-pc-windows-gnu.zip",
            "app-x86_64-pc-windows-msvc.zip",
            "app-x86_64-unknown-linux-gnu.tar.gz",
            "app-x64-setup.exe",
        ];
        assert_eq!(choose("", &names), Some(names[2]));
        assert_eq!(choose("", &names[3..]), None);
        assert_eq!(choose("", &["app.exe"]), None);
        assert_eq!(
            choose("APP-*.exe", &["app-2.exe", "app-2-arm64.exe"]),
            Some("app-2.exe")
        );
        let main = |wanted, is_named, paths: &[&'static str]| {
            rustyard::main_program(wanted, is_named, paths.iter().copied())
        };
        let paths = [
            r"a\helper.exe",
            r"a\tool-v1.2-windows-x64.exe",
            r"a\uninstall.exe",
        ];
        assert_eq!(main("tool.exe", true, &paths), Some(paths[1]));
        assert_eq!(main("other.exe", true, &paths), None);
        assert_eq!(main("other.exe", false, &paths), Some(paths[0]));
        assert_eq!(main("other.exe", false, &paths[2..]), None);
    }

    /// With the real names of some published versions.
    #[test]
    fn right_file_is_chosen() {
        let ripgrep = [
            "ripgrep-16.0.0-aarch64-pc-windows-msvc.zip",
            "ripgrep-16.0.0-i686-pc-windows-msvc.zip",
            "ripgrep-16.0.0-x86_64-apple-darwin.tar.gz",
            "ripgrep-16.0.0-x86_64-pc-windows-gnu.zip",
            "ripgrep-16.0.0-x86_64-pc-windows-msvc.zip",
            "ripgrep-16.0.0-x86_64-pc-windows-msvc.zip.sha256",
        ];
        assert_eq!(chosen("ripgrep", &ripgrep).as_deref(), Some(ripgrep[4]));
        assert_eq!(chosen("ripgrep", &ripgrep[..3]), None);
        let sumatra = [
            "SumatraPDF-3.6.1-install.exe",
            "SumatraPDF-3.6.1.zip",
            "SumatraPDF-3.6.1-64-install.exe",
            "SumatraPDF-3.6.1-64.zip",
            "SumatraPDF-3.6.1-arm64.zip",
        ];
        assert_eq!(chosen("sumatrapdf", &sumatra).as_deref(), Some(sumatra[3]));
        let app = catalog::find("sumatrapdf").unwrap();
        assert!(app.is_main("SumatraPDF-3.6.1-64.exe") && !app.is_main("SumatraPDF-3.6.1.exe"));
        let edit = [
            "edit-2.1.0-x86_64-windows-setup.exe",
            "edit-2.1.0-x86_64-windows.zip",
        ];
        assert_eq!(chosen("edit", &edit).as_deref(), Some(edit[1]));
        let zellij = [
            "zellij-no-web-x86_64-pc-windows-msvc.zip",
            "zellij-x86_64-pc-windows-msvc-installer.msi",
            "zellij-x86_64-pc-windows-msvc.zip",
        ];
        assert_eq!(chosen("zellij", &zellij).as_deref(), Some(zellij[2]));
        let mesa = [
            "mesa-d3d12-x64-26.3.3.7z",
            "mesa-lavapipe-x64-26.3.3.7z",
            "mesa-llvmpipe-arm64-26.3.3.7z",
            "mesa-llvmpipe-x64-26.3.3.7z",
        ];
        assert_eq!(chosen("mesa", &mesa).as_deref(), Some(mesa[3]));
        assert_eq!(chosen("lavapipe", &mesa).as_deref(), Some(mesa[1]));
        let dxvk = [
            "dxvk-native-2.7.1-steamrt-sniper.tar.gz",
            "dxvk-2.7.1.tar.gz",
        ];
        assert_eq!(chosen("dxvk", &dxvk).as_deref(), Some(dxvk[1]));
        let argus = ["Argus_0.9.2_x64-setup.exe", "Argus_0.9.2_x64.exe"];
        assert_eq!(chosen("argus", &argus).as_deref(), Some(argus[1]));
    }
}
