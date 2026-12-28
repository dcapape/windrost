# Development guide

How the source code is organized, how to test it and how to update third-party components. To prepare
your computer, see [Getting started](../README.md#getting-started).

- [Principles](#principles)
- [Source code](#source-code)
- [Tests](#tests)
- [Testing applications](#testing-applications)
- [Third-party components](#third-party-components)

## Principles

- **Public documentation only.** No leaked or decompiled Windows code.
- **The registry is only tested inside mi-os.** Never create, change or delete registry keys on the
  host Windows, not even temporary ones. [CLAUDE.md](../CLAUDE.md) has the full rule, in Spanish.
- **Do not pretend.** When something is not supported, a function returns an appropriate error instead
  of claiming success.
- Identifiers are in English. Comments, messages and commits are in Spanish.

## Source code

### Kernel

`kernel/` has no external libraries.

| Path in `kernel/src` | Contents |
|---|---|
| `arch/` | x86-64 segments, exceptions, interrupts, processors and PCI |
| `memory/` | Physical frames, page tables, heap and program memory |
| `scheduler.rs`, `stack.rs`, `sync.rs`, `wait.rs` | Threads, stacks, locks and waiting |
| `pe.rs`, `process.rs` | Loading executables and creating processes |
| `syscall.rs`, `syscall/`, `object.rs`, `port.rs` | System calls, objects and completion ports |
| `information.rs` | What programs can find out about other processes |
| `section.rs` | Memory shared between programs |
| `job.rs` | Job objects: groups of processes and their limits |
| `pipe.rs`, `pipe/` | Anonymous and named pipes |
| `window.rs`, `desktop.rs`, `input.rs`, `keyboard.rs` | Windows, screen composition, keyboard and mouse |
| `console.rs`, `terminal.rs`, `letters.rs` | Text consoles |
| `fs/` | IDE disk, FAT32, journal, open files and change notifications |
| `net/` | Intel e1000, IPv4, IPv6, UDP, TCP, DHCP and `\Device\Afd` |
| `power.rs` | Shutdown and restart, through ACPI |
| `tests.rs` | Tests that run inside the kernel |

The kernel stores windows, distributes input and composes the screen. `user32.dll` does the rest inside
each program, and `gdi32.dll` draws in the program's own memory. The kernel knows nothing about the
registry, which is implemented in `usuario/kernel32/src/registry/`.

### Libraries and programs

`usuario/` contains one folder for each system library, and these programs:

| Folder | Program |
|---|---|
| `gestor/` | Package manager, its catalog and the launcher used for commands |
| `ordenes/` | `cmd.exe`, `reg.exe` and Windows commands such as `dir` |
| `consola/` | Console window |
| `regedit/` | Registry editor |
| `explorer/` | File window |
| `msiexec/` | `.msi` installer |
| `shutdown/`, `tzutil/`, `scp/` | Shutdown, time zone and file copying over SSH |

Other folders:

| Folder | Contents |
|---|---|
| `comun/` | NT constants and structures shared by the kernel and the libraries |
| `programas/`, `ejemplos/` | Test programs. Those in `ejemplos/` are linked like any Rust program |
| `cortes/` | Simulates power cuts on a disk in memory, using the kernel's file system code |
| `xtask/` | Generates the ISO, controls VirtualBox, runs the tests and manages components |

`vm/`, `target/` and `third_party/` are generated and are not in the repository.

## Tests

```powershell
cargo xtask test bios-disco ventanas        # specific scenarios
cargo xtask test --cpu 2 bios-esfuerzo      # with a given number of processors
```

Scenarios run in temporary virtual machines that are deleted afterwards. Logs and screenshots are kept
in `target/test-vm`. The scenarios are defined in `xtask/src/main.rs`, and several run at once.

UEFI machines use a single processor and BIOS ones up to four, so that both cases are always tested.

| Scenario | What it tests |
|---|---|
| `bios-nucleo`, `efi-nucleo` | Kernel tests |
| `bios-usuario`, `efi-usuario` | User mode and system calls |
| `bios-disco`, `efi-disco` | File system |
| `bios-esfuerzo` | Many threads and programs at the same time |
| `cortes`, `cortes-registro` | Power cuts while writing to the disk and the registry |
| `escritorio`, `barra` | Desktop and taskbar |
| `ventanas`, `controles`, `comunes` | Windows and controls |
| `piezas` | Controls, dialogs, shaped windows, folder links, change notifications and pseudoconsoles |
| `completas` | Individual functions of many libraries |
| `vista`, `papelera`, `arrastrar` | Folder views, Recycle Bin, and drag and drop |
| `directwrite`, `tipografia`, `direct2d`, `gdiplus` | Text and 2D drawing |
| `tipos`, `modelo`, `trabajos` | Type libraries, text object model and job objects |
| `registro`, `reg`, `regedit` | Registry, only inside mi-os |
| `paquetes` | `.msi` packages |
| `direct3d`, `vulkan`, `opengl` | 3D graphics |
| `red`, `gestor` | Network and package manager. They need the Internet |

### Comparing with Windows

`comparar` runs the same programs on mi-os and on your Windows, and requires the same output and exit
code. Drawing is compared pixel by pixel. `completas`, `direct3d`, `vulkan` and `opengl` also run a part
on Windows.

> [!WARNING]
> `cargo xtask test` with no names includes `comparar`. Programs that use the registry must never be
> added to the `COMPARED` list. The `registro` scenario compares with the answers saved in
> `xtask/src/registro.txt` instead. `tipos`, `modelo`, `trabajos`, `directwrite`, `tipografia` and
> `direct2d` also compare with saved answers from Windows.

### Trying a program

`cargo xtask run C:\path\program.exe` starts the program in your `mi-os` machine.

To test one with its whole folder in a temporary machine, use `cargo xtask probar`, with the folder, the
command to run and the keys to press. It saves a screenshot after each step in `target/probar`.

## Testing applications

`cargo xtask apps [name]...` installs apps in a temporary machine and uses them as described in
`usuario/gestor/pruebas.txt`: it runs commands, types, clicks and checks the output. For interactive
programs, it saves screenshots in `target/apps`, which must be reviewed by hand.

To add an app to the package manager, add a line to `usuario/gestor/catalogo.txt`. The format is
described at the top of the file.

## Third-party components

[COMPONENTES.md](../COMPONENTES.md) lists everything that is not part of mi-os. It is generated from
`componentes.txt`, `Cargo.toml`, `Cargo.lock` and the package manager's catalog, so do not edit it by
hand. The tests fail if it is out of date.

| Command | What it does |
|---|---|
| `cargo xtask componentes` | Regenerate the inventory |
| `cargo xtask componentes preparar` | Download the required versions and build the desktop |
| `cargo xtask componentes novedades` | List components with a new version |
| `cargo xtask componentes actualizar rustls` | Update one and run all the tests |
| `cargo xtask componentes actualizar` | Update all those that do not break compatibility |

If a test fails, `actualizar` restores the previous files. Because it runs all the tests, it also runs
programs on your Windows.

Versions are exact, so nothing changes unless you ask for it. To use a new library, pin its version in
`Cargo.toml` and explain its purpose in `componentes.txt`. Rust itself is updated with
`rustup update stable`.

The desktop and Rustyard come from forks with changes for mi-os:
[RustShell](https://github.com/dcapape/RustShell/tree/mi-os) and
[Rustyard](https://github.com/dcapape/rustyard/tree/mi-os).
