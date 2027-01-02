# windrost

**An NT-style operating system written from scratch in Rust that runs unmodified 64-bit Windows programs.**

windrost has its own kernel, [37 system libraries of its own](#libraries), such as `ntdll.dll`,
`kernel32.dll` and `user32.dll`, and a desktop with a taskbar and a Start menu. It boots on BIOS and
UEFI and is developed and tested on VirtualBox.

![The windrost desktop with the Start menu open](docs/images/desktop.png)

> [!NOTE]
> windrost is an experimental project. It is not a replacement for Windows, its security has
> not been audited, and outside virtual machines it has only been tried on one laptop. Inside windrost the interface is
> still in Spanish, except for some programs that also have English, such as the firewall, the font viewer and the image viewer, and so are
> most source comments; this documentation and the build tool (`xtask`) are
> in English.

## Contents

- [Highlights](#highlights)
- [Screenshots](#screenshots)
- [Getting started](#getting-started)
- [Everyday commands](#everyday-commands)
- [Application compatibility](#application-compatibility)
- [Libraries](#libraries)
- [Architecture](#architecture)
- [Testing](#testing)
- [Current limitations](#current-limitations)
- [Documentation](#documentation)
- [Third-party components](#third-party-components)
- [License](#license)

## Highlights

- **Its own kernel.** Preemptive scheduling on up to 64 processors, virtual memory with demand
  paging, NT-style objects and system calls, named pipes, I/O completion ports and a PE loader. The
  kernel links no external libraries.
- **Windows libraries written in Rust.** Processes, files, the registry, windows, common controls and
  dialogs, GDI, GDI+, Direct2D and DirectWrite, COM, sockets, TLS and certificates, among others.
- **A crash-safe disk.** A standard NTFS volume with a write-ahead journal that keeps the file
  system consistent if the power goes out.
- **3D graphics without a GPU.** Direct3D 8 to 12, Vulkan 1.4 and OpenGL 4.6 run on the CPU, through
  DXVK, vkd3d-proton and Mesa.
- **A complete desktop.** Taskbar, Start menu with search, desktop icons, console windows, task
  manager, settings, text editor, registry editor, image viewer, video and music player and an early web
  browser.
- **Touch screens.** Those of USB, and those of laptops and tablets through I2C, with a driver that is [outside the kernel](docs/user-guide.md#touch-screens), and
  an [on-screen keyboard](docs/user-guide.md#on-screen-keyboard).
- **Fonts to write with.** A [pack](docs/user-guide.md#fonts) of 18 free families, three of them with the
  widths of Calibri, Cambria and Georgia, and a viewer that shows and installs fonts.
- **The Windows command line.** `cmd` with its `.bat` files, and commands such as `robocopy`, `findstr`,
  `tar`, `certutil`, `netsh`, `netstat` and `curl`, with the usual options.
- **The Unix one.** `bash`, `git`, `ls`, `awk` and the rest of what programs expect from Git Bash, without
  installing it.
- **Services, scheduled tasks and permissions.** With `sc`, `schtasks` and `icacls`, and with the
  windows of the services (`services.msc`) and the tasks (`taskschd.msc`). There is an event log, with
  its window (`eventvwr`), and registry keys have permissions too. Who uses a file or a key can be audited. Those of a file are also in its properties.
- **Several users.** Each account has its password, its folder and its settings, and the kernel keeps the
  others out of them. `lusrmgr.msc`, `net user` and `net localgroup` manage the accounts and the groups.
- **Device Manager.** `devmgmt.msc` shows the hardware of the computer, the driver of each device and the
  problems that it has, like the one of Windows. The programs also find it, with `setupapi` and `cfgmgr32`.
- **Shared folders.** `net use` and `net share` use the folders of other computers and share yours, with
  SMB 2 and 3.
- **Windows drivers, some of them.** The kernel loads `.sys` files as services, and those of PCI and USB devices, with
  their `.inf`, from the Device Manager or `pnputil`. They can be made with WDM or with KMDF. Many of those of
  manufacturers still do not work.
- **User Account Control and a firewall.** Programs cannot change the system without asking you first, in a
  window that no program can answer, and nothing comes in from the network without a rule.
- **Private keys that programs cannot take.** Only a guardian reads them. It asks before a program uses the
  key of another one, or takes any key out.
- **Wifi, Bluetooth and USB.** WPA2 and WPA3, wireless keyboards, mice and headphones, and USB sticks, with
  drivers for a few [adapters](#current-limitations).
- **Four ways to install software.** The built-in package manager, `winget`, the Rustyard app store
  and `.msi` packages.
- **Automated testing.** Scenarios run in temporary virtual machines. Many of them compare the output
  of a program on windrost with the output of the same program on Windows.

## Screenshots

All of these were taken inside windrost, running in a virtual machine.

| | |
|:---:|:---:|
| ![arke file manager](docs/images/file-manager.png) | ![Task manager](docs/images/task-manager.png) |
| **File manager.** [arke](docs/user-guide.md#file-manager), included with windrost and rendered with Direct3D on the CPU | **Task manager.** [taskman](https://github.com/aufkrawall/taskman), included with windrost |
| ![Firewall](docs/images/firewall.png) | ![A confined console](docs/images/fewer-rights.png) |
| **Firewall.** [Its rules](docs/user-guide.md#firewall), the open connections and what has been blocked, in English or Spanish | **Programs with fewer rights.** A console opened with [`runas`](docs/user-guide.md#programs-with-fewer-rights) can change neither Windows nor the firewall |
| ![Settings](docs/images/settings.png) | ![Registry editor](docs/images/registry-editor.png) |
| **Settings.** [Network, screen, sound, Bluetooth, languages](docs/user-guide.md#settings) and more | **Registry editor.** Shows which program created and last changed each value |
| ![Rustyard app store](docs/images/rustyard.png) | ![SumatraPDF](docs/images/sumatrapdf.png) |
| **App store.** [Rustyard](https://github.com/rustyardorg/rustyard), for programs written in Rust | **SumatraPDF.** An unmodified Windows program showing a PDF |
| ![The question of User Account Control](docs/images/user-account-control.png) | ![OpenGL test program](docs/images/opengl.png) |
| **User Account Control.** [The question](docs/user-guide.md#user-account-control) before Settings changes the Internet time | **OpenGL.** A test program drawn by Mesa's llvmpipe |
| ![Font viewer](docs/images/fonts.png) | ![Characters of a font](docs/images/font-characters.png) |
| **Font viewer.** [Every family](docs/user-guide.md#fonts), written with its own letters | **Characters.** Those that a font has, by Unicode blocks |

## Getting started

### Requirements

- 64-bit Windows, where windrost is built. It can also be built [on Linux](docs/development.md#on-linux).
- [Rust](https://rustup.rs) and [VirtualBox](https://www.virtualbox.org).
- An Internet connection the first time, to download the [third-party components](#third-party-components).

### Build and run

```powershell
winget install Rustlang.Rustup
winget install Oracle.VirtualBox

git clone https://github.com/dcapape/windrost.git
cd windrost
cargo xtask components prepare   # download the third-party components and build the desktop
cargo xtask run                    # build the ISO, create the virtual machine and start it
```

If you do not have the Visual Studio C++ tools, use Rust's GNU toolchain:
`rustup set default-host x86_64-pc-windows-gnu`.

The first `run` creates a virtual machine called `mi-os`, with 2 GB of memory, up to four processors
and a 4 GB disk. The disk is kept between runs, in `vm/disco.vhd`.

> [!IMPORTANT]
> If the virtual machine is already on, `cargo xtask run` turns it off before starting the new
> version. Save your work first.

### First steps inside windrost

The mouse goes in and out of the window of the virtual machine by itself, the screen takes the size of
that window, and text and images are copied and pasted between Windows and windrost
([more](docs/user-guide.md#in-virtualbox)).
Press the Windows key to open the Start menu. The file manager, arke, is included. You can install a
complete shell from the terminal:

```
gestor install brush      bash-compatible shell
```

windrost asks before installing it, because programs open
[without the rights of an administrator](docs/user-guide.md#user-account-control). For a command that needs
them, put `sudo` in front.

## Everyday commands

Run these on Windows, from the root of the repository:

| Command | What it does |
|---|---|
| `cargo xtask run` | Builds windrost and starts the virtual machine |
| `cargo xtask run --efi` | The same, with UEFI firmware |
| `cargo xtask run C:\path\program.exe a b` | Copies a program into windrost and runs it at startup |
| `cargo xtask build` | Only generates `target/windrost.iso` |
| `cargo xtask build --livecd` | Generates `target/windrost-livecd.iso`, which keeps `C:` in memory, shows and records what it finds in the computer, and [does not touch its disks](docs/user-guide.md#without-any-disk) |
| `cargo xtask components prepare` | Downloads the third-party components and builds the desktop |
| `cargo xtask components update <library>` | Updates one, runs all the tests, and undoes the change if any fails |
| `cargo xtask gestor install ripgrep` | Starts windrost and runs its package manager |
| `cargo xtask test bios-disk windows` | Runs specific test scenarios, with a quick build |
| `cargo xtask apps ripgrep` | Installs an app in a temporary machine and tests it |
| `cargo xtask try C:\path\folder program.exe [keys]` | Runs a program with its whole folder in a temporary machine |
| `cargo xtask measure` | Measures disk, processor and program startup speed |

Run `cargo xtask` with no arguments for the full list. The [user guide](docs/user-guide.md) covers
what you can do inside windrost.

## Application compatibility

windrost runs 64-bit programs whose functions are provided by its libraries. That includes ordinary Rust
programs, C++ programs with exceptions, and many published Windows applications. If a program calls a
missing function, windrost shows its name on screen.

Of the 52 applications tested up to December 30, 2026:

| Result | Count | Applications |
|---|:---:|---|
| Do their job | 40 | bat, boa, brush, choose, coreutils, dfdu, difftastic, diffutils, dust, eza, fd, fend, findutils, grep, hexyl, hyperfine, jaq, just, lsd, miniserve, nushell, ouch, pinget, PlayForge, procs, rage, resvg, ripgrep, sd, sed, skim, starship, trippy, turso, typst, viu, wasmi, xan, xh, zoxide |
| Display their interface | 11 | arke, bottom, edit, helix, kibi, miro, notepad0, Rustyard, SumatraPDF, taskman, yazi (without its icons) |
| Tested in part | 1 | zellij: its commands work, but opening a session has not been tested again since it stopped responding |

See [Compatibility](docs/compatibility.md) for what each library supports and what is missing.

## Libraries

windrost has 37 system libraries of its own, written in Rust. Windows splits the same functions among
more files, so some of them also answer to other names: a program that asks for `advapi32.dll` gets
`kernel32.dll`. The `api-ms-win-*` and `ext-ms-win-*` names are resolved in the same way.

They implement what the tested programs need, not everything in Windows.
[Compatibility](docs/compatibility.md#library-details) says what each one supports and what is
missing.

| Library | What it provides | Also answers to |
|---|---|---|
| **System** | | |
| `ntdll` | System calls, DLL loader, heap, thread synchronization, exceptions | |
| `kernel32` | Processes, threads, files, memory, consoles, the registry | `advapi32`, `userenv`, `bcryptprimitives`, `psapi`, `pdh`, `powrprof`, `setupapi`, `cfgmgr32`, `netapi32`, `authz`, `avrt`, `cryptsp`, `imagehlp`, `normaliz`, `dbghelp`, `lz32`, `wtsapi32`, `hid`¹, `winusb`¹, `bluetoothapis`, `bthprops.cpl`, `winscard`¹, `winbio`¹, `tbs`¹, `newdev`¹, `credui`¹, `mpr`, `httpapi`¹, `fwpuclnt`¹, `ndfapi`¹, `nci`¹, `cldapi`¹, `ktmw32`¹, `rstrtmgr`¹, `dbgeng`¹, `sas`¹ |
| `kernelbase` | The functions that Windows has here and not in `kernel32`; the rest are those of `kernel32` | |
| `msi` | The documented functions of Windows Installer: packages, transforms, patches, and installing and removing | |
| `wevtapi` | The event log: queries, subscriptions and bookmarks | |
| `aclui` | The page with the permissions of what each program keeps | |
| `sfc` | Which files belong to the system, for the installers | |
| `tdh` | What the events of a trace have inside: those of the kernel, those of TraceLogging and those of XML manifests | |
| `taskschd`, `mstask` | The scheduled tasks, for the programs | |
| `rpcrt4` | Unique identifiers (UUID) and the addresses of remote services; calls always fail | |
| `version` | The version information of programs and DLLs | |
| **C and C++ runtime** | | |
| `msvcrt` | The C library and C++ exceptions | `ucrtbase`, `vcruntime140`, `vcruntime140_1` |
| `msvcp140`² | The C++ standard library of Visual Studio 2015 and later | `msvcp140_1`, `msvcp140_2`, `msvcp140_atomic_wait`, `msvcp140_codecvt_ids` |
| **Windows and drawing** | | |
| `user32` | Windows, messages, menus, dialogs and basic controls | `uiautomationcore` |
| `gdi32` | GDI drawing, fonts and printing to PDF | `winspool.drv`, `mscms` |
| `gdiplus` | GDI+: smoothed shapes, text, images and metafiles | |
| `msimg32` | Gradients, and images with transparency | |
| `d2d1` | Direct2D | |
| `dwrite` | DirectWrite: fonts, text layout and glyphs | |
| `d3dcompiler_47`² | The HLSL shader compiler | `d3dcompiler_43`, `d3dcompiler_46` |
| `usp10` | Uniscribe: text in several scripts and directions | |
| `uxtheme` | Visual styles; answers that they are turned off | |
| `dwmapi` | Desktop composition: clear frames, cloaked windows and thumbnails, without blur or mica. Also what `d3d11` lacks for the apps of the store | `dcomp`¹ |
| `imm32` | Input methods; answers that there are none | |
| `oleacc` | Accessibility (`IAccessible`) | |
| **Controls and dialogs** | | |
| `comctl32` | Common controls, version 6 | |
| `comdlg32` | Open, save, color, font, find, replace and print dialogs | |
| `msftedit` | The rich text control | |
| **Shell and COM** | | |
| `shell32` | Folders, shortcuts, file operations; also HTTP downloads | `shlwapi`, `shcore`, `urlmon`, `wininet`, `winhttp` |
| `combase` | COM, the clipboard, drag and drop, compound documents | `ole32`, `oledlg`¹ |
| `oleaut32` | `BSTR`, `VARIANT`, `SAFEARRAY` and type libraries | `propsys`, `windowscodecs`¹ |
| **Network and security** | | |
| `ws2_32` | Winsock 2 and DNS queries | `mswsock`, `dnsapi` |
| `wsock32` | The sockets of the oldest programs | |
| `iphlpapi` | Network cards, addresses, routes and connections, and the wifi networks | `dhcpcsvc`, `dhcpcsvc6`, `sensapi`, `traffic`¹, `wlanapi` |
| `crypt32` | Certificates, signatures, hashes and encryption | `bcrypt`, `ncrypt`, `wintrust`, `cryptui`¹ |
| `secur32` | TLS through Schannel | `sspicli`, `security` |
| `wldap32`¹ | LDAP directories | |
| **Sound, video and 3D** | | |
| `winmm` | Timers, and playing sound with `waveOut` and `PlaySound` | `dinput8`¹, `dxva2`¹, `msacm32`¹, `msvfw32`¹, `avifil32`¹, `avicap32`¹ |
| `mmdevapi` | Sound devices and WASAPI | |
| `mfplat` | Media Foundation: playing video and sound files | `mf`, `mfplay`, `mfreadwrite`, `evr` |
| `dsound` | DirectSound | |
| `xaudio2_9` | XAudio2 and X3DAudio | `xaudio2_9redist`, `xaudio2_8`, `xaudio2_7`, `x3daudio1_7`, `xapofx1_5` |
| `vulkan-1` | The Vulkan loader, in front of lavapipe | |
| `d3d12`¹ | Direct3D 12 | |

¹ Only there so that the programs that ask for it can start. It has no device, service or window
behind it, and says so with the error that Windows gives in that case.

² Based in part on other projects: `msvcp140` on Microsoft's STL, and `d3dcompiler_47` on the shader
compiler of [wie](https://github.com/dcapape/wie). [COMPONENTS.md](COMPONENTS.md) gives the details.

These seven are not ours. They are included as their projects publish them:

| Library | What it provides | Project |
|---|---|---|
| `d3d8`, `d3d9`, `d3d10core`, `d3d11`, `dxgi` | Direct3D 8 to 11, translated to Vulkan | [DXVK](https://github.com/doitsujin/dxvk) |
| `vulkan_lvp` | Vulkan 1.4 on the CPU (lavapipe) | [Mesa](https://gitlab.freedesktop.org/mesa/mesa) |
| `opengl32` | OpenGL 4.6 on the CPU (llvmpipe) | [Mesa](https://gitlab.freedesktop.org/mesa/mesa) |

## Architecture

```
┌──────────────────────────────────────────────────────────────────┐
│  Windows programs       desktop, consoles, apps, command line    │
├──────────────────────────────────────────────────────────────────┤
│  3D graphics            DXVK · vkd3d-proton · Mesa               │
├──────────────────────────────────────────────────────────────────┤
│  Win32 libraries        user32 · gdi32 · shell32 · comctl32      │
│                         combase · ws2_32 · crypt32 · …           │
│                         kernel32 · msvcrt                        │
├──────────────────────────────────────────────────────────────────┤
│  ntdll                  system calls, DLL loader, heap           │
╞══════════════════════════ user / kernel ═════════════════════════╡
│  Kernel                 processes, threads, memory, objects      │
│                         windows and input · NTFS and journal     │
│                         TCP/IP · PE loader · ACPI power          │
├──────────────────────────────────────────────────────────────────┤
│  Limine                 BIOS and UEFI boot                       │
└──────────────────────────────────────────────────────────────────┘
```

| Folder | Contents |
|---|---|
| [`kernel/`](kernel) | The kernel |
| [`usuario/`](usuario) | The system libraries and the programs included with windrost |
| [`comun/`](comun) | NT constants and structures shared by the kernel and the libraries |
| [`bluetooth/`](bluetooth) | The Bluetooth protocols, and a made-up radio to test them |
| [`firmware/`](firmware) | Where the files that adapters need are kept, and how they are read |
| [`inf/`](inf) | How the files that install drivers are read |
| [`kmdf/`](kmdf) | The framework that most of today's Windows drivers are made with |
| [`ndis/`](ndis) | What the Windows drivers of network cards are made with |
| [`usbd/`](usbd) | What the Windows drivers of USB devices are made with |
| [`wifi/`](wifi) | The wifi protocols and, apart, the keys of WPA2 and WPA3 and the drivers of the real cards, each one in a file that is only loaded if its card is there, with made-up access points and chips to test them |
| [`programas/`](programas), [`ejemplos/`](ejemplos) | Test programs |
| [`i2c/`](i2c) | The touchpad, the touch screen and the loudspeaker amplifiers of some laptops, with a made-up laptop to test them |
| [`touch/`](touch) | What touch screens say and what the fingers mean, with made-up ones to test them |
| [`usb/`](usb) | The USB hubs, the reports of HID devices and the descriptors for WinUSB, with made-up ones to test them |
| [`cortes/`](cortes) | Power-loss simulator for the file system |
| [`xtask/`](xtask) | Build tool: generates the ISO, controls VirtualBox and runs the tests |

The [development guide](docs/development.md) describes the source code in more detail.

## Testing

The tests start temporary virtual machines, separate from your own, and check their output:

```powershell
cargo xtask test bios-kernel bios-user    # kernel and user-mode basics
cargo xtask test desktop windows          # desktop and windows
cargo xtask test power-cuts               # simulated and real power cuts
```

> [!WARNING]
> `cargo xtask test` with no names runs every scenario. Some of them, such as `compare`, also run
> test programs on your own Windows to compare the results, and open windows on it.

Registry tests run only inside windrost, never on the host, as the
[development guide](docs/development.md#principles) says.

## Current limitations

- **Hardware:** almost everything has been tested only in virtual machines, and there is no GPU
  acceleration. Of real computers, only one laptop has been tried. Use only
  [the image that keeps `C:` in memory](docs/user-guide.md#without-any-disk) on them: the normal one looks
  for disks.
- **USB and Bluetooth:** only keyboards, mice, USB sticks with FAT32, exFAT or NTFS (and Btrfs or ZFS, only to read them), and, over Bluetooth, also
  loudspeakers and headphones. Programs can talk on their own to HID and WinUSB devices.
  Of the Bluetooth adapters that need a firmware file, only those of MediaTek have it, and no real
  adapter has been tested yet.
- **Wifi:** there is a driver for many cards of MediaTek, Intel, Realtek, Qualcomm Atheros and Ralink, inside
  the computer or by USB: [the list](docs/compatibility.md#wifi). Of the real ones, only an MT7922 has been tried: it finds
  networks, but nobody has come into one with it yet. Everything else is there, with WPA2 and WPA3, and
  is tested with a made-up card.
- **Windows drivers:** those that are software and those of PCI devices, if they are made with WDM or KMDF.
  There are no network, sound, disk, display or USB drivers of Windows, nor minifilters, so many of those of manufacturers
  do not work. A driver that fails stops the whole system, as on Windows.
- **Shared folders:** only files, not printers. The computers of the network are not found by themselves:
  their name or address has to be known.
- **Programs:** only 64-bit ones. Direct3D 12 stops at feature level 11_1.
- **Network:** the firewall has no profiles for each kind of network, and IPv6 has not been tested on a
  real network.
- **Security:** programs ask before changing the system, but, unless you change the permissions of a file,
  they can read and change all of yours. Accounts are kept apart from each other, but only one can be signed in
  at a time. The disk is not encrypted, with or without a password, the sandbox
  of the web browser is recent, and nobody has audited any of this, so do not use windrost with sensitive
  data.
- **Printing:** only to a PDF file.

The full list is in [Compatibility](docs/compatibility.md#system-limitations).

## Documentation

| Document | Contents |
|---|---|
| [User guide](docs/user-guide.md) | Desktop, command line, installing software, settings, User Account Control, disk, network and shutdown |
| [Compatibility](docs/compatibility.md) | What each library supports, graphics and known limitations |
| [`ntdll` functions that do no real work](docs/ntdll.md) | Those that always give the same answer, what they answer and why |
| [Commands, certificates and keys](docs/commands-and-certificates.md) | What is done and what is missing of the Windows commands, the certificates and the private keys |
| [Development guide](docs/development.md) | Source code layout, tests and updating components |
| [Component inventory](COMPONENTS.md) | Version, license and purpose of everything third-party |
| [GPL exception](EXCEPTION.md) | Additional permission for programs that run on windrost |

## Third-party components

windrost builds on the work of other open-source projects, including
[Limine](https://github.com/limine-bootloader/limine),
[RustShell](https://github.com/Alttrest/RustShell),
[Mesa](https://gitlab.freedesktop.org/mesa/mesa),
[DXVK](https://github.com/doitsujin/dxvk),
[vkd3d-proton](https://github.com/HansKristian-Work/vkd3d-proton),
[sspi-rs](https://github.com/Devolutions/sspi-rs),
[rav1d](https://github.com/memorysafety/rav1d),
[Symphonia](https://github.com/pdeljanov/Symphonia),
[uutils coreutils](https://github.com/uutils/coreutils),
[brush](https://github.com/reubeno/brush),
[Grit](https://github.com/gitbutlerapp/grit),
[Microsoft's coreutils](https://github.com/microsoft/coreutils),
[rsurl](https://github.com/KarpelesLab/rsurl),
[Pinget](https://github.com/Devolutions/pinget),
[Rustyard](https://github.com/rustyardorg/rustyard),
[PlayForge](https://github.com/zheerkhalid/playforge),
[Sanderling](https://github.com/sanderlingbrowser/sanderling),
[mpv](https://github.com/mpv-player/mpv),
[taskman](https://github.com/aufkrawall/taskman) and
[notepad0](https://github.com/claudehenchoz/notepad0).
[COMPONENTS.md](COMPONENTS.md) lists all of them with their versions and licenses.

windrost includes decoders for H.264, H.265 and AAC, among other formats. Their source code is under free
licenses, but some countries may have patents on these formats, which those licenses do not cover. If
you distribute windrost or use it in a product, check what applies where you are.

windrost is written using public documentation only. It contains no leaked or decompiled Windows code.

windrost is an independent project, not affiliated with or endorsed by Microsoft. Windows and Direct3D
are trademarks of Microsoft Corporation.

## License

Copyright © 2026 dcapape

windrost is free software: you can use, modify and distribute it under the terms of the
[GNU General Public License, version 3](LICENSE), or any later version. It comes without any
warranty. If you distribute windrost, modified or not, you must also provide its source code under this
license.

The programs that run on windrost are not affected: an [additional permission](EXCEPTION.md) lets them
use any license. Third-party components keep their own licenses.
