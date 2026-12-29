# mi-os

**An NT-style operating system written from scratch in Rust that runs unmodified 64-bit Windows programs.**

mi-os has its own kernel, its own `ntdll.dll`, `kernel32.dll`, `user32.dll` and more than twenty
other system libraries, and a desktop with a taskbar and a Start menu. It boots on BIOS and UEFI and
is developed and tested on VirtualBox.

![The mi-os desktop with the Start menu open](docs/images/desktop.png)

> [!NOTE]
> mi-os is an experimental project. It is not a replacement for Windows, it does not enforce user
> permissions, and it has only been tested in virtual machines. Inside mi-os the interface is still
> in Spanish, as are most source comments; this documentation and the build tool (`xtask`) are in
> English.

## Contents

- [Highlights](#highlights)
- [Screenshots](#screenshots)
- [Getting started](#getting-started)
- [Everyday commands](#everyday-commands)
- [Application compatibility](#application-compatibility)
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
- **A crash-safe disk.** A standard FAT32 volume with a write-ahead journal that keeps the file
  system consistent if the power goes out.
- **3D graphics without a GPU.** Direct3D 8 to 12, Vulkan 1.4 and OpenGL 4.6 run on the CPU, through
  DXVK, vkd3d-proton and Mesa.
- **A complete desktop.** Taskbar, Start menu with search, desktop icons, console windows, task
  manager, text editor and registry editor.
- **Four ways to install software.** The built-in package manager, `winget`, the Rustyard app store
  and `.msi` packages.
- **Automated testing.** Scenarios run in temporary virtual machines. Many of them compare the output
  of a program on mi-os with the output of the same program on Windows.

## Screenshots

All of these were taken inside mi-os by its automated tests.

| | |
|:---:|:---:|
| ![arke file manager](docs/images/file-manager.png) | ![Task manager](docs/images/task-manager.png) |
| **File manager.** [arke](docs/user-guide.md#file-manager), rendered with Direct3D on the CPU | **Task manager.** [taskman](https://github.com/aufkrawall/taskman), included with mi-os |
| ![Rustyard app store](docs/images/rustyard.png) | ![Registry editor](docs/images/registry-editor.png) |
| **App store.** [Rustyard](https://github.com/rustyardorg/rustyard), for programs written in Rust | **Registry editor.** Shows which program created and last changed each value |
| ![SumatraPDF](docs/images/sumatrapdf.png) | ![OpenGL test program](docs/images/opengl.png) |
| **SumatraPDF.** An unmodified Windows program showing a PDF | **OpenGL.** A test program drawn by Mesa's llvmpipe |

## Getting started

### Requirements

- 64-bit Windows, where mi-os is built.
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

The first `run` creates a virtual machine called `mi-os`, with 1 GB of memory, up to four processors
and a 4 GB disk. The disk is kept between runs, in `vm/disco.vhd`.

> [!IMPORTANT]
> If the virtual machine is already on, `cargo xtask run` turns it off before starting the new
> version. Save your work first.

### First steps inside mi-os

Click inside the virtual machine to capture the mouse, and press the right Ctrl key to release it.
Press the Windows key to open the Start menu. A simple file window (`explorer`) is included. You can
install a complete file manager and shell from the terminal:

```
gestor install arke       file manager
gestor install brush      bash-compatible shell
```

## Everyday commands

Run these on Windows, from the root of the repository:

| Command | What it does |
|---|---|
| `cargo xtask run` | Builds mi-os and starts the virtual machine |
| `cargo xtask run --efi` | The same, with UEFI firmware |
| `cargo xtask run C:\path\program.exe a b` | Copies a program into mi-os and runs it at startup |
| `cargo xtask build` | Only generates `target/mi-os.iso` |
| `cargo xtask components prepare` | Downloads the third-party components and builds the desktop |
| `cargo xtask components update <library>` | Updates one, runs all the tests, and undoes the change if any fails |
| `cargo xtask gestor install ripgrep` | Starts mi-os and runs its package manager |
| `cargo xtask test bios-disk windows` | Runs specific test scenarios, with a quick build |
| `cargo xtask apps ripgrep` | Installs an app in a temporary machine and tests it |
| `cargo xtask try C:\path\folder program.exe [keys]` | Runs a program with its whole folder in a temporary machine |
| `cargo xtask measure` | Measures disk, processor and program startup speed |

Run `cargo xtask` with no arguments for the full list. The [user guide](docs/user-guide.md) covers
what you can do inside mi-os.

## Application compatibility

mi-os runs 64-bit programs whose functions are provided by its libraries. That includes ordinary Rust
programs, C++ programs with exceptions, and many published Windows applications. If a program calls a
missing function, mi-os shows its name on screen.

Of the 51 applications tested on December 29, 2026:

| Result | Count | Applications |
|---|:---:|---|
| Do their job | 39 | bat, boa, brush, choose, coreutils, dfdu, difftastic, diffutils, dust, eza, fd, fend, findutils, grep, hexyl, hyperfine, jaq, just, lsd, miniserve, nushell, ouch, pinget, procs, rage, resvg, ripgrep, sd, sed, skim, starship, trippy, turso, typst, viu, wasmi, xan, xh, zoxide |
| Display their interface | 10 | arke, bottom, edit, helix, kibi, notepad0, Rustyard, SumatraPDF, taskman, yazi (without its icons) |
| Tested in part | 1 | zellij: its commands work, but opening a session has not been tested again since it stopped responding |
| Do not start | 1 | miro: its drawing library needs the AVX registers of the processor, which mi-os does not use yet |

See [Compatibility](docs/compatibility.md) for what each library supports and what is missing.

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
│                         windows and input · FAT32 and journal    │
│                         TCP/IP · PE loader · ACPI power          │
├──────────────────────────────────────────────────────────────────┤
│  Limine                 BIOS and UEFI boot                       │
└──────────────────────────────────────────────────────────────────┘
```

| Folder | Contents |
|---|---|
| [`kernel/`](kernel) | The kernel |
| [`usuario/`](usuario) | The system libraries and the programs included with mi-os |
| [`comun/`](comun) | NT constants and structures shared by the kernel and the libraries |
| [`programas/`](programas), [`ejemplos/`](ejemplos) | Test programs |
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

Registry tests run only inside mi-os, never on the host. [CLAUDE.md](CLAUDE.md) explains why.

## Current limitations

- **Hardware:** tested only on VirtualBox. Sound can be played but not recorded, and
  there is no GPU acceleration.
- **Programs:** only 64-bit ones. Direct3D 12 stops at feature level 11_1.
- **Network:** there is no firewall, and IPv6 has not been tested on a real network.
- **Security:** there are no user permissions or sandboxing. Every program has full access to the
  system, so do not use mi-os with sensitive data.
- **Printing:** only to a PDF file.

The full list is in [Compatibility](docs/compatibility.md#system-limitations).

## Documentation

| Document | Contents |
|---|---|
| [User guide](docs/user-guide.md) | Desktop, command line, installing software, registry, disk and shutdown |
| [Compatibility](docs/compatibility.md) | What each library supports, graphics and known limitations |
| [Development guide](docs/development.md) | Source code layout, tests and updating components |
| [Component inventory](COMPONENTS.md) | Version, license and purpose of everything third-party |
| [Rules for working on mi-os](CLAUDE.md) | Why registry tests run only inside mi-os |
| [GPL exception](EXCEPTION.md) | Additional permission for programs that run on mi-os |

## Third-party components

mi-os builds on the work of other open-source projects, including
[Limine](https://github.com/limine-bootloader/limine),
[RustShell](https://github.com/Alttrest/RustShell),
[Mesa](https://gitlab.freedesktop.org/mesa/mesa),
[DXVK](https://github.com/doitsujin/dxvk),
[vkd3d-proton](https://github.com/HansKristian-Work/vkd3d-proton),
[sspi-rs](https://github.com/Devolutions/sspi-rs),
[uutils coreutils](https://github.com/uutils/coreutils),
[Pinget](https://github.com/Devolutions/pinget),
[Rustyard](https://github.com/rustyardorg/rustyard),
[taskman](https://github.com/aufkrawall/taskman) and
[notepad0](https://github.com/claudehenchoz/notepad0).
[COMPONENTS.md](COMPONENTS.md) lists all of them with their versions and licenses.

mi-os is written using public documentation only. It contains no leaked or decompiled Windows code.

mi-os is an independent project, not affiliated with or endorsed by Microsoft. Windows and Direct3D
are trademarks of Microsoft Corporation.

## License

Copyright © 2026 dcapape

mi-os is free software: you can use, modify and distribute it under the terms of the
[GNU General Public License, version 3](LICENSE), or any later version. It comes without any
warranty. If you distribute mi-os, modified or not, you must also provide its source code under this
license.

The programs that run on mi-os are not affected: an [additional permission](EXCEPTION.md) lets them
use any license. Third-party components keep their own licenses.
