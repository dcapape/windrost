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
- **The registry is only tested inside windrost.** Never create, change or delete registry keys on the
  host Windows, not even temporary ones.
- **Do not pretend.** When something is not supported, a function returns an appropriate error instead
  of claiming success.
- Identifiers are in English. Comments, messages and commits are in Spanish, except the comments of
  `usuario/msvcp140`, which are in English.

## Source code

### Kernel

`kernel/` has no external libraries.

| Path in `kernel/src` | Contents |
|---|---|
| `arch/` | x86-64 segments, exceptions, interrupts, processors and PCI |
| `memory/` | Physical frames, page tables, heap, program memory, page file, and the events of when memory is short (`pressure.rs`) |
| `scheduler.rs`, `stack.rs`, `sync.rs`, `wait.rs` | Threads, stacks, locks and waiting |
| `pe.rs`, `process.rs` | Loading executables and creating processes |
| `syscall.rs`, `syscall/`, `object.rs`, `port.rs` | System calls, objects and completion ports |
| `session.rs` | The sessions, the processes that windrost cannot go on without, and the end of the start, with `smss.exe` |
| `information.rs` | What programs can find out about other processes |
| `section.rs` | Memory shared between programs |
| `shared_page.rs` | The page with the time and the version that all programs see (`KUSER_SHARED_DATA`) |
| `driver/` | The drivers of Windows: what they find in `ntoskrnl.exe` (`exports.rs`), their devices and requests (`io.rs`), waits, timers and DPC (`dispatcher.rs`), memory, and loading them (`image.rs`). What they share with it is in `layout.rs`, as `wdm.h` has it. Those of a device of PCI have besides Plug and Play (`pnp.rs`, which also asks each driver what devices there are in its own), interrupts (`interrupts.rs`), also those by message (`messages.rs`), and registers and DMA (`hardware.rs`). Those of USB ask for everything with requests for the bus (`usb.rs`), which the thread of the ports does (`kernel/src/usb/foreign.rs`) |
| `helper.rs`, `redirector.rs` | What the kernel asks of a program because it does not know how to do it: the folders of other computers, of `lanman.exe`, and the registry, for the drivers, of `services.exe` |
| `job.rs` | Job objects: groups of processes and their limits |
| `pipe.rs`, `pipe/` | Anonymous and named pipes |
| `window.rs`, `desktop.rs`, `input.rs`, `keyboard.rs` | Windows, screen composition, keyboard and mouse |
| `window/composition.rs` | The frame behind the client area, cloaked windows and thumbnails, for `dwmapi` |
| `window/attention.rs` | Ctrl+Alt+Del, which only `winlogon.exe` is told about |
| `display.rs` | Modes, orientation and colors of the screen |
| `kept.rs` | The volume and the screen settings that are kept on disk |
| `console.rs`, `terminal.rs`, `letters.rs` | Text consoles |
| `inventory.rs` | Which devices there are, which driver has each one and what goes wrong. `usuario/kernel32/src/devices/` tells it to the programs as `setupapi` and `cfgmgr32` do, and installs the drivers of Windows (`install.rs`), which `inf/` knows how to read |
| `switching.rs` | Disabling and enabling the devices that windrost drives itself: the network card, the sound card and those of USB. `inventory.rs` keeps which ones are. `.github/boot.py --peripherals --twice` tests it with `windrost-test-dispositivos.iso` |
| `device.rs`, `virtio.rs` | What the drivers of the devices have in common |
| `fs/` | IDE, SATA, NVMe and VirtIO disks, the cache of that of `C:` (`cache.rs`), NTFS (`ntfs/`) and FAT32, Btrfs and ZFS to read them (`unix.rs`), journal, open files, change notifications, USB sticks and shared folders as drives |
| `installer.rs` | The installer, as it is seen. What it does is in `fs/installation.rs`: nothing can be written on a disk without the `Confirmation` that it gives for that one. `fs/partitions.rs` reads the GPT tables and says what there is in a disk |
| `net/` | The cards with a cable of Intel and Realtek, which are in `ethernet/`, AMD PCnet and VirtIO, IPv4, IPv6, UDP, TCP, DHCP, the firewall and `\Device\Afd` |
| `wifi/`, `second.rs` | The wifi card and what goes through it, and the second serial port, where the tests put made-up adapters. The passwords are not here, but in the service |
| `power.rs` | Shutdown and restart, through ACPI, after asking the programs; the power button |
| `host.rs`, `host/` | VirtualBox: pointer, size of the window, clock, shared clipboard and shared folders |
| `tests.rs` | Tests that run inside the kernel |

The kernel stores windows, distributes input and composes the screen. `user32.dll` does the rest inside
each program, and `gdi32.dll` draws in the program's own memory. The kernel knows nothing about the
registry, which is implemented in `usuario/kernel32/src/registry/`.

### Libraries and programs

`usuario/` contains one folder for each system library, and these programs:

| Folder | Program |
|---|---|
| `gestor/` | Package manager, its catalog and the launcher used for commands |
| `ordenes/` | `cmd.exe`, `reg.exe` and Windows commands such as `dir`. The `/?` texts of all of them are in `src/help.txt` |
| `utiles/` | The rest of the Windows commands: `utiles.exe` has those of files, text and system, and `redes.exe` those of the network. Also `rundll32.exe`, `regsvr32.exe`, `keeper.exe`, [the guardian of the keys](commands-and-certificates.md#the-guardian-of-the-keys), and `regserver.exe`, which writes in the registry of the user for the programs that are not administrators |
| `uac/` | `consent.exe`, which asks whether a program can have the rights of an administrator, and `UserAccountControlSettings.exe`. The programs ask it through `usuario/kernel32/src/elevation.rs`, and the kernel says who is asking |
| `ntfind/` | The `find` of DOS, by Microsoft. Only `main.rs` is ours: do not change the rest |
| `curl/`, `tar/` | `curl.exe`, which is the program of `rsurl` with another name (`build.rs`), and `tar.exe` |
| `unix/` | `unix.exe`: `awk`, `gzip`, `less`, `patch` and the other Unix commands that `coreutils` does not have. It also builds for Linux, to compare them with the real ones. The list of launchers is in `usuario/gestor/src/shortcut.rs` |
| `sevenzip/` | A library that reads and writes `.7z` files, for the manager and `tar.exe` |
| `consola/` | Console window |
| `regedit/` | Registry editor |
| `permissions/` | `permissions.exe`, the dialog that changes the permissions of one or several files. The page "Seguridad" of the properties, in `shell32/src/security_page.rs`, only shows them and opens it, as an administrator if needed. The dialog is that of `regedit/`, in `rules.rs` |
| `firewall/` | Rules of the firewall, that of windrost (`mios.rs`) or that of Windows (`windows.rs`). It shares `native.rs` and `form.rs` with `regedit/` |
| `msi/`, `msiexec/` | The installer of `.msi` packages. All of it is in `msi.dll`, as on Windows: `exports.rs` has the list of its functions and `engine/` is what installs. `msiexec.exe` only starts it. The format, the queries, the transforms and what is decided with a package are in `installer/`, at the root, whose tests run on any system |
| `drivers/` | The drivers of windrost that are not in the kernel. They are not in the image: they are published in [windrost-drivers](https://github.com/dcapape/windrost-drivers), and `drvinst.exe` downloads them when there is a device for them. `sd_host/` is the one of the SD card readers, and `ejemplos/src/bin/sd_card.rs` tests it with that of QEMU (`boot.py --card`). They offer their disks to the kernel with `WindrostAttachDisk` (`kernel/src/driver/disks.rs`). `usb_camera/` is the one of the USB cameras, which `usuario/mfplat/src/camera.rs` gives to programs; `ejemplos/src/bin/camera_test/` tests it with one that is only in `.github/usb_devices.py` (`boot.py --camera`). `amd_microphone/` is the one of the microphones of some laptops with a processor of AMD, which it offers with `WindrostAttachMicrophone` (`kernel/src/driver/microphone.rs`); no virtual machine has its chip, so `ejemplos/microphone_driver` has a made-up one, and `ejemplos/src/bin/microphone_test.rs` records with it (`boot.py --sound`) |
| `mmc/` | `mmc.exe`, the windows that `services.msc`, `taskschd.msc`, `eventvwr.msc`, `devmgmt.msc` and `lusrmgr.msc` open. `eventvwr.exe` is a copy of it. It shares files with `regedit/` and `firewall/`. The local users and groups are in `src/users/`. The Device Manager is in `src/devices/`, and only uses functions that Windows also has. `online.rs` looks for drivers on the Internet, in an index that `inf/src/catalogue.rs` reads and `cargo xtask drivers` makes. `drvinst.rs` is `drvinst.exe`, which installs on its own those that windrost signs: `cargo xtask drivers` signs them if it is given the key in `DRIVERS_KEY`, `cargo xtask build-drivers <folder>` builds those of `drivers/` and leaves them as that one wants them, which are also in `C:\Pruebas\drivers` of the images with the tests, with an `install.cmd`, and `cargo xtask drivers-key` makes that key (`xtask/src/signing.rs`). What windrost trusts is in `usuario/crypt32/raices/drivers.pem` |
| `services/` | `services.exe`, the service manager, the task scheduler and the event log. It also tells the windows what is plugged in (`devices.rs`), brings the programs that are used the most to the cache of the disk (`superfetch.rs`) and locks the session (`session.rs`), and `winlogon.exe` (`winlogon.rs`) asks who signs in, opens the desktop and shows the security screen of Ctrl+Alt+Del (`attention.rs`). It has the drivers loaded (`drivers.rs`). What the programs ask it is in `usuario/kernel32/src/services.rs`, and what is said between them, in `comun/src/service.rs` |
| `startup/` | The programs that windrost starts with. The kernel opens `smss.exe`, which prepares the drive letters, the page files and the files left for the next start, and opens one `csrss.exe` for each session, `wininit.exe` in session 0 and `winlogon.exe` in session 1. `csrss.exe` knows the order in which programs close, the letters of `subst`, and shows the notices of programs without a window. `wininit.exe` keeps `services.exe` and `lsass.exe` open, and has the timed shutdowns. If `smss.exe`, `csrss.exe` or `wininit.exe` ends, windrost stops. How they are asked is in `comun/src/csr.rs` and `usuario/kernel32/src/csr.rs` |
| `accounts/` | `lsass.exe`, which keeps the accounts, the groups, the passwords, the local policy and who is signed in, checks who comes in with NTLM, and is the only one that asks the kernel for the credentials of an account. Its rules are in the `accounts/` of the root, which is also tested on Linux. What the programs ask it is in `usuario/kernel32/src/accounts.rs` |
| `aclui/` | The page with the permissions of what each program keeps, with the dialogs of `regedit/` |
| `taskschd/`, `mstask/` | The objects with which programs make tasks, those of now and those of before Windows Vista |
| `wevtapi/` | The event log, for the programs |
| `tdh/` | What the events of the traces have inside. The classes of the kernel are in `comun/src/mof.rs` |
| `lanman/` | `lanman.exe`, the shared folders: the client and the server of SMB, each one in its service |
| `update/` | `windrost-update.exe`, Windrost Update: its service, `wuauserv`, which `services.exe` creates the first time (`store.rs`), and its window |
| `fontview/` | Font viewer. It draws the samples itself, from the outlines of each file (`font.rs`), and shares `native.rs` with `regedit/` and `folder.rs`, which knows what there is in `C:\Windows\Fonts`, with `gdi32/`, `dwrite/` and `gdiplus/` |
| `viewer/` | Viewer of pictures and videos, with GDI+ and Media Foundation. What does not need Windows is a library (`pictures.rs`): the order of the files, the zoom, the scaling and taking the frames out of a GIF or an APNG, each one as a file that GDI+ can open. `cargo test -p viewer --lib` tests it. It shares `native.rs` with `regedit/` and `paint.rs` with `firewall/` |
| `osk/` | The on-screen keyboard. Where the keys are, what pressing them does and how they are drawn is a library without anything of Windows, which `cargo test -p osk` tests on any system. The window is in `window.rs` |
| `touchscreen/` | `touchscreen.exe`, the driver of the touch screens, which is a service and not a part of the kernel: it finds them with `cfgmgr32.dll`, reads them through the HID interfaces that the kernel offers to programs, and gives each finger to the window where it falls or, if it does not want it, moves the mouse with `SendInput`. The other half of it is `usuario/user32/src/finger.rs` |
| `explorer/` | File window |
| `player/` | Plays `.wav` files |
| `camera/` | Shows what a camera sees, and takes photos |
| `wlansvc/` | The wifi service: profiles, passwords and keys. The kernel opens it when there is a wifi card |
| `shutdown/`, `tzutil/`, `scp/` | Shutdown, time zone and file copying over SSH |

Three libraries use Rust's standard library, because the crates that they are made with need it:
`sspi_rs/`, `mfplat/` (Media Foundation) and `mfcodecs/`. The last one reads the video files and decodes
them, and only `mfplat.dll` uses it. What they pass to each other is in `mfcodecs/src/shared.rs`.

Other folders:

| Folder | Contents |
|---|---|
| `comun/` | NT constants and structures shared by the kernel and the libraries |
| `bluetooth/` | The Bluetooth protocols, from the radio up, without any input or output of their own. The kernel uses them, and so do their tests, which run on this Windows: `cargo test -p bluetooth`. It also has a made-up radio with devices around it |
| `ethernet/` | The network cards with a cable of Intel and Realtek. It does not know how they are plugged in: the kernel reaches them in `kernel/src/net/cabled.rs`. `cargo test -p ethernet` tests them with made-up chips, and the kernel tests, with the cards that `boot.py --cards` puts in the virtual machine |
| `firmware/` | Where the files that adapters need each time they are turned on are kept, and how they are compressed. `cargo xtask components prepare` downloads them, `xtask` puts them in the image with their licenses, and the kernel reads them. They never go inside the kernel: their licenses do not allow it to be under the GPL |
| `inf/` | The `.inf` files, which say how a driver is installed: what they copy and write, and which model is for a device. `cargo test -p inf` tests it |
| `kmdf/` | KMDF, installed as `System32\drivers\wdfldr.sys`: what Windows has in `wdfldr.sys` and `Wdf01000.sys`. It is a driver like those that use it: it only asks `ntoskrnl.exe` for things, and the kernel knows nothing about it except how to load a driver that uses another one. It is written from the headers of Microsoft (`wdf*.h`). `table.rs` has the functions by their number, and says which are missing; `names.rs`, their names. Everything is an object with a parent (`object.rs`); `children.rs` has the devices that a driver finds in its own when it is that of a bus; starting and stopping a device is in `pnp.rs`, and the requests, in `queue.rs` and `request.rs`. `ejemplos/kmdf_driver` tests it, with the `edu` device of QEMU and, for having several messages, its `igb` card: `windrost-test-kmdf.iso` |
| `ndis/` | NDIS, installed as `System32\drivers\ndis.sys`: what the drivers of network cards find in Windows. It is another driver, like `kmdf/`, with which it shares what the kernel offers (`kmdf/src/nt.rs`). Besides that, it uses four functions of the kernel that Windows does not have (`kernel/src/driver/network.rs`): with them it gives a card to the network, and takes it away. `layout.rs` has the structures, from the documentation of Microsoft; `driver.rs`, what a driver registers, and Plug and Play; `adapter.rs`, each card and its frames; and `buffers.rs`, what carries them. `ejemplos/ndis_driver` tests it, with the RTL8139 card of QEMU: `windrost-test-ndis.iso`, which is opened with `boot.py --miniport` |
| `usbd/` | `System32\drivers\usbd.sys`, with the few functions that it has in Windows: reading the descriptors of a USB device and preparing requests. The requests of KMDF are in `kmdf/src/usb.rs`. `ejemplos/usb_driver`, which is made with WDM, and `ejemplos/usb_framework_driver`, with KMDF, test all of it with devices made up by `.github/usb_devices.py`: `windrost-test-usb.iso`, which is opened with `boot.py --usb` |
| `wifi/` | The wifi protocols, like `bluetooth/`: frames, networks and coming into one. The passwords and the keys of WPA2 and WPA3 are apart, in `wifi/keys`, because they need libraries, and the kernel has none. `cargo test -p wifi -p wifi-keys` tests them with the examples of the standard and a made-up access point. The drivers of the real cards are libraries too, and do not know how they are plugged in: `wifi/mediatek` is that of the MT7902, MT7920, MT7921, MT7922, MT7925, MT7927 and MT7928, by USB and by PCI Express, with what is only of the last one in `wifi/mediatek/src/newer`; `wifi/mediatek-old`, that of the MT7612; `wifi/mediatek-7601`, that of the MT7601; `wifi/qualcomm`, that of the Qualcomm Atheros QCA6174, QCA9377 and QCA988X; `wifi/qualcomm-ax`, that of the QCA6390, WCN6855 and WCN7850; `wifi/intel`, that of the cards from the 7260 to the BE201, with those from before the AX200 in `wifi/intel/src/old`; `wifi/realtek`, that of the Realtek ones with 802.11n and 802.11ac, by USB and by PCI Express; `wifi/realtek-ax`, that of its wifi 6 and 7 ones; `wifi/atheros`, that of the AR5416 and AR9xxx; `wifi/ralink`, that of the RT2800, RT61, RT73, RT2500 and RT2400; `wifi/broadcom`, that of those of Broadcom that come into the networks by themselves; `wifi/marvell`, that of those of Marvell, which is our own code, written from a description of the chips and not from the driver of Linux, because its license does not allow it; and `wifi/card`, what they have in common. `cargo test -p wifi-card -p wifi-mediatek -p wifi-mediatek-old -p wifi-mediatek-7601 -p wifi-intel -p wifi-realtek -p wifi-realtek-ax -p wifi-qualcomm -p wifi-qualcomm-ax -p wifi-atheros -p wifi-ralink -p wifi-broadcom -p wifi-marvell` tests them with made-up chips and, if `WIFI_FIRMWARE` says in which folder they are, also with the real files. None of them is in the kernel: each one is a `.sys` of `wifi/drivers`, which comes in the disk, in `C:\Windows\System32\DriverStore\InBox`, and is only loaded if its card is there. What they and the kernel say to each other is in `wifi/src/apart.rs`, with a version: a driver made for another one does not start, and that of the system is used. `wifi/driver` is their side of it and `kernel/src/driver/wireless.rs`, that of the kernel, with `kernel/src/usb/wireless.rs` for USB. `wifi/packages` writes their `.inf` from the lists of cards of each library: `cargo run -p wifi-packages` after changing one, and `cargo test -p wifi-packages` says if it is missing. They are also published in [windrost-drivers](https://github.com/dcapape/windrost-drivers), to update them without the system |
| `gpt/` | The GPT partition tables: reading both copies, writing them and choosing where a partition fits. It reaches the disk through the trait `Blocks`, and knows nothing about the kernel. `cargo test -p gpt` tests it with damaged tables, on Windows and on Linux |
| `cow/` | Btrfs and ZFS, only to read them, with their checksums and their compressions, without any library. It reaches the disk through the trait `Source`, which cannot write, and knows nothing about the kernel: `kernel/src/fs/unix.rs` makes them look like the other volumes. `cargo test -p cow` tests it with two small volumes that Linux has made, whole, damaged and forged. `tests/images/make.py` makes them again and, with `--large`, others with each compression and checksum, which are compared with what Linux sees if `COW_IMAGES` says in which folder they are |
| `i2c/` | What laptops have connected through I2C, the touchpad, the touch screen and the amplifiers of some loudspeakers: how they are found in the ACPI tables, their controller, how each one is used, and what the fingers mean. The kernel uses it, and so do its tests, with a made-up laptop: `cargo test -p i2c` |
| `touch/` | What the reports of the touch screens say, and what the fingers mean. `usuario/touchscreen` uses it. `cargo test -p touch` tests it with made-up screens |
| `usb/` | Where each USB device is plugged in, and how the hubs are used, without any controller. The kernel uses it, and so do its tests, with made-up hubs: `cargo test -p usb`. VirtualBox has no hubs, so what the controller is told is tested on GitHub, with those of QEMU (`.github/boot.py --hubs`). It also reads what the reports of a HID device have inside, and the descriptors that ask for WinUSB: `.github/boot.py --devices` plugs in some of them, made up by `.github/usb_devices.py` |
| `programas/`, `ejemplos/` | Test programs. Those in `ejemplos/` are linked like any Rust program. `ejemplos/videos/` has the clips of `video.exe`, made with FFmpeg |
| `cortes/` | Simulates power cuts on a disk in memory, also on one with a GPT table, using the kernel's file system code. With `--plugged` it only does the volumes without a journal, which are those of USB sticks. With `--save-sticks FOLDER` it leaves one in each format, which `.github/volumes.py` checks with `fsck` in Linux. With `--save FILE` it leaves an NTFS image for another system to check, and with `--read FILE [NEW]` it reads one, and changes it into `NEW` |
| `recursos/fondos/` | The pictures for the desktop, which are our own, and `generar.py`, which draws them |
| `terceros/` | Our changes to `brush`, which is `bash`, and to Grit, which is `git`, with the versions that they are for. `cargo xtask components prepare` downloads their code, applies them and builds it: see its [README](../terceros/README.md) |
| `xtask/` | Generates the ISO, controls VirtualBox, runs the tests and manages components |

`vm/`, `target/` and `third_party/` are generated and are not in the repository.

## Tests

```powershell
cargo xtask test bios-disk windows        # specific scenarios
cargo xtask test --cpu 2 bios-stress      # with a given number of processors
cargo xtask test --final bios-disk        # with the same build as the ISO
```

Scenarios run in temporary virtual machines that are deleted afterwards. Logs and screenshots are kept
in `target/test-vm`. The scenarios are defined in `xtask/src/main.rs`, and several run at once.

Each machine that is on boots from an image of its own, `machine-0.iso` and those that follow, and the next
test uses it again: only the lines that tell windrost what to run are written. They are in the same
folder, and can be deleted when no test is running.

The scenarios that only run programs and look at what they write share a machine with those of their
group, in `TOGETHER`, if more than one of them is asked for. Each one still has its own log. One that
fails there is run again in a machine of its own, and that is the result that counts; the same goes
for those that the group did not get to. If it only fails in the group, it says so: one of the
programs before it has probably left something behind.

With names, the tests use the `quick` build: a change in a DLL is compiled in seconds instead of half a
minute. `--final` uses the optimised one of the ISO, which is worth running before publishing. Without
names it is always the optimised one.

UEFI machines use a single processor and BIOS ones up to four, so that both cases are always tested.
UEFI ones also have half as much memory again, because the firmware keeps a part and the whole image has to fit.

| Scenario | What it tests |
|---|---|
| `bios-kernel`, `efi-kernel` | Kernel tests |
| `bios-user`, `efi-user` | User mode and system calls |
| `bios-disk`, `efi-disk` | File system |
| `folder-dates` | The date of a folder changes with the names it has, and only with them. `usb-stick` tests the same on FAT32 |
| `old-disk` | A disk with the folders of earlier versions: they move, what is no longer used goes, and what the user removed does not come back |
| `bios-stress` | Many threads and programs at the same time |
| `power-cuts`, `power-cuts-registry` | Power cuts while writing to the disk and the registry. The first one also simulates them on Windows, with disks of someone else and journals that name sectors outside the partition |
| `desktop`, `taskbar`, `notification-area`, `desktop-bin` | Desktop, taskbar, icons of other programs and the Recycle Bin of the desktop |
| `desktop-drag` | Dragging files in the desktop: onto a folder, from and to Arke, and to the Recycle Bin, looking at the disk after each one |
| `windows`, `controls`, `common` | Windows and controls |
| `parts` | Controls, dialogs, shaped windows, folder links, change notifications and pseudoconsoles |
| `completed` | Individual functions of many libraries |
| `cpp-library` | The C++ library, `MSVCP140.dll`, and its exceptions |
| `avx` | The AVX registers with threads and exceptions. The processor must have them |
| `printing` | Print dialogs and the PDF printer |
| `view`, `recycle-bin`, `drag` | Folder views, Recycle Bin, and drag and drop |
| `drag-between` | Dragging text, rich text and files from one program to another |
| `directwrite`, `typography`, `direct2d`, `gdiplus` | Text and 2D drawing |
| `system-dlls` | Libraries without which many programs do not start. It needs the Internet |
| `types`, `model`, `jobs` | Type libraries, text object model and job objects |
| `registry`, `reg`, `regedit` | Registry, only inside windrost |
| `windows-commands` | The Windows commands that are programs, called from `cmd`. Some write in the registry, so it is not compared with Windows |
| `tab-key` | The Tab key in `cmd`, which completes the names of the files |
| `saved-keys` | The guardian of the private keys: who can use them, its questions, answered with the keyboard, and what the other programs cannot touch |
| `signed-messages` | Messages that are signed and encrypted, and certificates made by windrost |
| `services`, `services-restart`, `services-window` | The services, also after restarting, and their window. The first one also tests that of Windrost Update |
| `wifi-drivers` | The drivers of the wifi cards: that all of them can be loaded, that none is without its card and, with a made-up one (`ejemplos/wifi_test_driver`) on a PCI device that windrost does not use, that its networks arrive and that it comes and goes |
| `drivers`, `drivers-restart` | A driver of Windows, `ejemplos/test_driver`: loading it, what a program asks of it and what it finds out about the kernel on its own |
| `property-pages` | The pages that other programs add to the properties, the DLLs with COM classes that they install, and `aclui.dll` |
| `tasks`, `tasks-restart`, `tasks-window`, `old-tasks` | Scheduled tasks, with `schtasks`, with their objects, also those of `mstask.dll`, and with their window |
| `event-log` | The event log, with `advapi32`, `wevtapi` and its commands |
| `event-schemas` | What the events of the traces have inside, with `tdh` |
| `session` | Locking and unlocking the session, and who is told |
| `composition` | `dwmapi`: the pace, the frame behind the client area, cloaked windows and thumbnails |
| `attention` | Ctrl+Alt+Del, that programs do not see it, and what its screen offers |
| `permissions`, `permissions-restart` | The permissions of the files, with `icacls`, `takeown` and `advapi32` |
| `file-moving` | What permissions something has after moving it, with `MoveFile`, `move` and Explorer, against what Windows 11 answered |
| `file-deletion` | Who can delete, move, rename and overwrite a file, by its own permissions and those of its folder. What is expected is what Windows 11 answered to the same program |
| `file-permissions-window` | The pages "Seguridad" and "Acceso efectivo" of the properties of a file, those of several at once, and the dialog that changes them |
| `object-permissions`, `key-permissions-window` | Those of the registry keys and of the tasks, and the window of `regedit` |
| `network-folders` | Shared folders: the computer uses its own |
| `firewall` | Rules of the firewall with `netsh` and with its window, only inside windrost |
| `fonts` | The font pack with GDI, DirectWrite and GDI+, installing and removing a font, and the font viewer, only inside windrost |
| `image-viewer` | The viewer of pictures: the arrows, the zoom under the pointer, GIF, APNG and a video, the dark mode and both languages, only inside windrost |
| `virtualbox-window`, `shared-clipboard`, `power-button` | What is done from the window of VirtualBox. The clipboard is one for the test, not yours |
| `shared-folders` | The folders that VirtualBox shares, made for the test, as drives |
| `saved-state`, `saved-state-sata`, `saved-state-nvme`, `saved-state-virtio` | Saving the state of the machine with sound, network and files in use, and going on, with each set of devices |
| `sata-disk`, `efi-sata-disk`, `nvme-disk`, `virtio-disk` | The file system on the other disks |
| `foreign-disks`, `foreign-disks-sata`, `foreign-disks-nvme` | Disks that are not of windrost (blank, with something behind a blank start, MBR, GPT and both): not a single sector changes |
| `usb-unix` | Sticks with Btrfs and ZFS, which Linux has made: all that they have, their links, and that they cannot be changed |
| `memory-disk`, `memory-untouched` | `C:` in memory: the file system, and that neither an NVMe disk that windrost would format nor a USB stick is touched |
| `acpi-clock` | The kernel tests with the timer measured with the ACPI clock, as in the computers where the PIT is stopped |
| `virtio-network`, `pcnet-network`, `pcnet-old-network` | The other network cards. They need the Internet |
| `vmsvga-window`, `vboxsvga-window`, `efi-vmsvga-window` | The screen with the other graphics cards |
| `time-sync`, `clock-after-pause` | Setting the time, by hand and over the network, and recovering what the clock missed while the machine was paused |
| `settings` | Settings window: time zone, country, and date, number and money formats |
| `settings-tree` | Tree of the settings window: each row opens its page, and only its branch, pressed with the mouse |
| `settings-network` | Network pages of the settings window, typed as a person would |
| `settings-sound` | Sound pages of the settings window, and the volume after a restart |
| `settings-bluetooth` | Bluetooth pages of the settings window, with the made-up radio |
| `bluetooth` | The functions of Bluetooth, pairing with a keyboard, a loudspeaker, a phone and two mice, and what they do then, also after a restart. The made-up radio is on the second serial port of the machine: the one of your computer is not used |
| `wifi` | Going into the networks of a made-up card, on the second serial port, with WPA2 (and TKIP for what goes to everyone), with WPA3, open and hidden, and `netsh wlan`. Also after a restart. What goes through the air is left in `wifi.radio.txt` |
| `settings-wifi` | Wifi page of the settings window, with the same card |
| `taskbar-bluetooth` | The Bluetooth icon of the taskbar and its menu, with the made-up radio |
| `touchpad` | A made-up touchpad moves the pointer, scrolls with two fingers and presses the right button with two in front of a program. The virtual machines do not have any |
| `usb-kernel`, `usb-input` | The USB controller, with a disc drive, a keyboard and a mouse of VirtualBox |
| `touch-screen` | The touch screen of VirtualBox, with each gesture, the messages of each finger, its driver being stopped and opened again, typing with the on-screen keyboard, also in a window of an administrator, and answering `consent.exe` with a finger. Only on Linux |
| `touch-screen-i2c` | A made-up touch screen through I2C, like the touchpad, which the real driver reads for a program |
| `usb-stick` | Two USB sticks made by the test, one of them plugged in and out while it is used, and what is in it afterwards, read from Windows |
| `usb-eject` | Ejecting a stick in each of the ways that programs have, with something open in it and without |
| `device-notices` | Programs and windows are told that a stick comes and goes |
| `file-cache` | The cache of the disk: what it holds, its limits, and that it gives its memory to the programs |
| `file-cache-restart` | `SysMain` brings what was used before restarting, so that reading it does not need the disk |
| `usb-format` | Formatting a stick in each format, with `format` and with the window, writing on it, ejecting it and unplugging it in the middle of writing. In the CI, in QEMU, `.github/boot.py --stick` also looks at it with `fsck` |
| `settings-mouse` | The speed of the mouse, its buttons, its wheel and the double click, from programs and from the settings window, also after a restart |
| `two-sound-cards` | The same as `game-sound`, and recording, but the first card is discarded, as when it is that of the screen. VirtualBox only has one: it is started twice |
| `paging` | More memory than the machine has, from one program and from two at once: it goes to the page file and comes back without changes |
| `settings-memory` | The page file chosen in the settings window: a custom size, none and the one the system manages, each after a restart |
| `settings-keyboard` | Keyboard layouts, their accents and how to change them, the repetition, and the sticky, filter and toggle keys, also after a restart |
| `screen-capture` | Copying what is seen on the screen, and the screenshots of RustShell: what they leave in the clipboard and in the folder of the user |
| `settings-taskbar` | The options of the taskbar in the settings window, which it follows at once, and those kept by earlier versions |
| `settings-personalization` | The background, the colors, the icons of the desktop, Start, the pointer and the themes in the settings window |
| `taskbar-keyboard` | The layout in use, in the taskbar, and changing it with a click |
| `settings-language` | Which of the texts of a program is given, those that are apart in `.mui` files, and changing the language from the settings window |
| `settings-display` | Modes and colors of the screen, from programs and from the settings window, with the desktop open, and after a restart |
| `volume-slider` | Volume slider of the taskbar: it must not go back to the previous volume |
| `sound`, `game-sound` | What is really heard with `waveOut`, WASAPI, DirectSound and XAudio2, in a recording that VirtualBox makes. `sound` also records, from a microphone that is silent |
| `ac97-sound` | The same as `sound`, with the other sound card |
| `sound-file` | The same, with the test sound that comes with windrost, opened with a double click |
| `playforge`, `playforge-file` | A video and that same sound, in the media player that comes with windrost |
| `network-settings`, `network-startup` | Choosing the address, the DNS servers, the kind of network and the proxy, and keeping them after a restart. Also what confined programs reach |
| `packages` | `.msi` packages |
| `msi-library` | Functions of `msi.dll`: databases, features, patches, and the DLLs of the packages |
| `direct3d`, `vulkan`, `opengl` | 3D graphics |
| `network`, `manager` | Network and package manager. They need the Internet |

### On GitHub

Each push runs `.github/workflows/ci.yml`. A Windows machine checks the format, runs the unit tests and
builds the ISOs, which can be downloaded for 14 days from the page of that run. There is no VirtualBox there, so
Linux machines start them in QEMU, with `.github/boot.py`: the desktop, with BIOS and UEFI and with and
without a disk, and the tests that the kernel runs by itself, which `cargo xtask build --tests` puts in ISOs
of their own. The rest of the scenarios only run with `cargo xtask test`.

`.github/install.py` installs windrost there with the keyboard, on SATA, NVMe and VirtIO, with UEFI and two
disks. It sees that on a real computer it refuses, cuts the power halfway through and installs it again, checks the disk with `sgdisk`, `fsck.vfat` and
`ntfsfix`, starts it without the ISO, sees that a file is still there after a restart, and that the other disk is
identical. To run it on Windows, tell it where QEMU and its firmware are with `--qemu` and `--firmware`.

A tag that starts with `v` also publishes both ISOs as a release, if everything else has passed. The lists
that come from the Windows that builds are different there: the names of countries, languages and time
zones are in English, and the time zone at the start is UTC.

### On Linux

`xtask` also builds windrost and runs its tests on a Linux with VirtualBox, such as that of a NAS. It needs:

- Rust, with `rustup target add x86_64-pc-windows-gnu x86_64-unknown-none`.
- A C linker for Linux (`cc`) and that of MinGW-w64 (`x86_64-w64-mingw32-gcc`). Only the program is used:
  the libraries are those that Rust publishes for Windows, which `xtask` downloads to `target`.
- `curl`, `git`, `7z`, `tar`, and `python3` with the `vboxapi` that VirtualBox installs, which moves
  the mouse. VirtualBox is looked for in `/usr/lib/virtualbox`, or where `VBOX_APP_HOME` says.
- The time zones, countries, keyboards and languages, which come from a Windows and are not in the
  repository. They are taken once from an image that was built there, such as that of a release:

  ```bash
  cargo xtask regional windrost.iso
  ```

  They are kept in `third_party/regional`. Those of a release are in English, and some tests expect the
  names of a Windows in Spanish.

The tests that run programs of ours on Windows, or use its clipboard, are left out, and say so: `compare`,
`completed`, `shared-clipboard` and one of those of the saved state, among others. `direct3d`, `vulkan` and
`opengl` run, but are not compared. Each machine that is on counts as four processors, so there are fewer at
the same time than on Windows. `adapter` only works on Windows.

### Comparing with Windows

`compare` runs the same programs on windrost and on your Windows, and requires the same output and exit
code. Drawing is compared pixel by pixel. `completed`, `direct3d`, `vulkan` and `opengl` also run a part
on Windows.

> [!WARNING]
> `cargo xtask test` with no names includes `compare`. Programs that use the registry must never be
> added to the `COMPARED` list. The `registry` scenario compares with the answers saved in
> `xtask/src/registro.txt` instead. `types`, `model`, `jobs`, `directwrite`, `typography`,
> `direct2d` and `cpp-library` also compare with saved answers from Windows.

### Trying a program

`cargo xtask run C:\path\program.exe` starts the program in your `mi-os` machine.

To test one with its whole folder in a temporary machine, use `cargo xtask try`, with the folder, the
command to run and the keys to press. It saves a screenshot after each step in `target/try`.

### Trying a real USB adapter

`cargo xtask adapter 0489:e0d8` takes the Bluetooth adapter with those numbers from your Windows, plugs
it into a temporary machine, shows what windrost does with it and gives it back. Meanwhile, Windows does
not have it. `VBoxManage list usbhost` says the numbers.

VirtualBox can only take an adapter when Windows meets it again. For one that is inside the computer,
the command says which USB hub has to be restarted, as administrator, and waits for it.

It has not worked yet: on Windows 11 build 26300, with VirtualBox 7.2.24, Windows kept the MT7922 that is
inside a laptop, also after restarting its hub. No other adapter has been tried.

## Testing applications

`cargo xtask apps [name]...` installs apps in a temporary machine and uses them as described in
`usuario/gestor/pruebas.txt`: it runs commands, types, clicks and checks the output. For interactive
programs, it saves screenshots in `target/apps`, which must be reviewed by hand.

To add an app to the package manager, add a line to `usuario/gestor/catalog.txt`. The format is
described at the top of the file.

## Third-party components

[COMPONENTS.md](../COMPONENTS.md) lists everything that is not part of windrost. It is generated from
`components.txt`, `Cargo.toml`, `Cargo.lock` and the package manager's catalog, so do not edit it by
hand. The tests fail if it is out of date.

| Command | What it does |
|---|---|
| `cargo xtask components` | Regenerate the inventory |
| `cargo xtask components prepare` | Download the required versions, and build the desktop, the settings window, `bash` and `git`. The first time, `git` takes several minutes |
| `cargo xtask components news` | List components with a new version |
| `cargo xtask components update rustls` | Update one and run all the tests |
| `cargo xtask components update` | Update all those that do not break compatibility |

If a test fails, `update` restores the previous files. Because it runs all the tests, it also runs
programs on your Windows.

Versions are exact, so nothing changes unless you ask for it. To use a new library, pin its version in
`Cargo.toml` and explain its purpose in `components.txt`. Rust itself is updated with
`rustup update stable`.

The desktop, Rustyard and the web browser come from forks with changes for windrost:
[RustShell](https://github.com/dcapape/RustShell/tree/mi-os),
[Rustyard](https://github.com/dcapape/rustyard/tree/mi-os) and
[Sanderling](https://github.com/dcapape/sanderling/tree/mi-os).

GitHub builds Sanderling, because it needs Microsoft's compiler and more than an hour. To publish a
version, merge the original into the branch `mi-os` and change `VERSION` in
`.github/workflows/windrost.yml`. `gestor` offers the latest one that is published, and the ISO brings the
one in `components.txt`.

The settings window is ours, in
[windrost-settings](https://github.com/dcapape/windrost-settings), because it is also for Windows 10
and 11. It only talks to windrost through Windows functions and three of `kernel32.dll` that Windows does
not have: `MiosVersion`, which it also uses to know where it is, `MiosSetUserLocale`, which chooses
the language of the formats, and `MiosSetUserLanguages`, which chooses those of the programs. The list
of all the keyboard layouts comes from `MiosListKeyboards`, in `user32.dll`. The taskbar and Internet time have no
functions in Windows: the window writes registry values, which RustShell and `w32tm` read. What Windows
also has is under its names and with its numbers: the clock, the position, the size, the alignment, the
search, the grouping of windows and the small icons of the taskbar, the size of the icons of the desktop,
the slideshow and Internet time. Only what Windows does not have, such as which icons the notification
area shows, is in `HKCU\Software\RustShell`. RustShell looks first at the value of Windows, then at the
one that it used to keep there and last at its own file; `src/options.rs`, `src/shown.rs` and
`src/background.rs` say what each number means.
The network is changed on both with `netsh` and `ipconfig`, and the proxy with `wininet.dll`. To change
the window, publish a version there, from **Actions**, update it in `components.txt` and run
`cargo xtask components prepare`. An installed windrost does not need the last two: `gestor` offers the
latest version that is published.

The ISO brings the window twice: as an app of `gestor`, in `C:\Program Files\Gestor\configuracion`, and in
`C:\Windows\configuracion.exe`. The system always opens the second one, which opens the first one if it is
installed.

The languages of the formats, like the time zones and the countries, are not in the repository:
`xtask` extracts them from the Windows where windrost is built (`xtask/src/languages.rs`). So are the
keyboard layouts (`xtask/src/keyboards.rs`), from the `kbd*.dll` files; `comun/src/keyboard.rs` explains
their format.

These other forks are unmodified copies, kept to take useful parts from. So far windrost has wie's shader
compiler, in `usuario/d3dcompiler`, Redox's Intel HD Audio driver, in `kernel/src/sound`, and sspi-rs, in
`usuario/sspi_rs`. When a part comes in, note its origin, commit and license in
`components.txt`.

| Fork | Original and commit | License | What for |
|---|---|---|---|
| [wie](https://github.com/dcapape/wie) | [wie-project/wie](https://github.com/wie-project/wie), `c5c95fde` | LGPL-3.0 | Shader compiler for `d3dcompiler_47.dll`, and XAudio2 |
| [sspi-rs](https://github.com/dcapape/sspi-rs) | [Devolutions/sspi-rs](https://github.com/Devolutions/sspi-rs), `77d42adb` | MIT or Apache-2.0 | NTLM and Kerberos sign-in |
| [rust-dos](https://github.com/dcapape/rust-dos) | [dividebysandwich/rust-dos](https://github.com/dividebysandwich/rust-dos), `61c24a67` | GPL-2.0-or-later | DOS programs; not inside a DLL unless its author accepts our [exception](../EXCEPTION.md) |
| [redox-drivers](https://github.com/dcapape/redox-drivers) | [redox-os/drivers](https://github.com/redox-os/drivers), `20ffe4d7` | MIT | Older sound drivers, for reference |
| [redox-base](https://github.com/dcapape/redox-base) | [redox-os/base](https://gitlab.redox-os.org/redox-os/base) on GitLab, `9397a4ee` | MIT | Sound: `ihdad` (Intel HD Audio) and `ac97d` |

- wie is LGPL, so what comes from it goes in a DLL of its own, as `usuario/d3dcompiler` does, with its
  `LICENSE` and its `NOTICE`. Leave out `d3dcompiler/native.rs`, which
  calls Wine's DLL, and `guest-dlls/wine`, which holds Wine's files.
- sspi-rs is used as published on crates.io, not from the fork. Its `network_client` is off, because it
  brings an HTTP client: `usuario/sspi_rs/src/network.rs` talks to the Kerberos server.
- `redox-os/drivers` is archived. Both sound drivers continue in `redox-os/base`, with fixes that
  redox-drivers does not have, so take them from redox-base.
- `kernel/src/sound/hda.rs` comes from `ihdad`, with its license in `LICENSE-redox`. `ac97d` is not in
  windrost.
- redox-base is a plain copy, because the original is not on GitHub, and it does not update itself. To
  bring it up to date, run this in a clone of it:
  `git pull --ff-only https://gitlab.redox-os.org/redox-os/base.git main`, and then `git push`.
