# User guide

How to use windrost once it is running. To build and start it, see
[Getting started](../README.md#getting-started).

- [Virtual machine](#virtual-machine)
- [Desktop](#desktop)
- [Console windows](#console-windows)
- [Command line](#command-line)
- [Installing software](#installing-software)
- [Settings](#settings)
- [Fonts](#fonts)
- [Touch screens](#touch-screens)
- [On-screen keyboard](#on-screen-keyboard)
- [Registry](#registry)
- [User Account Control](#user-account-control)
- [Services and scheduled tasks](#services-and-scheduled-tasks)
- [Shared folders of the network](#shared-folders-of-the-network)
- [Disk](#disk)
- [Time zone](#time-zone)
- [Copying files over SSH](#copying-files-over-ssh)
- [Shutting down and restarting](#shutting-down-and-restarting)
- [In VirtualBox](#in-virtualbox)

## Virtual machine

- `cargo xtask run` creates the machine the first time. If it is already on, it is turned off before
  the new version starts.
- It uses up to four processors. Change that with `--cpu`, placed right after the command:
  `cargo xtask run --cpu 1`.
- The system log is also written to `vm/serie.log`.
- In a git worktree, the machine is called `mi-os-<folder>`, so it does not affect the main one.
- To start without the desktop, give `run` the path of a program.

If the desktop closes, windrost opens it again. If it fails as soon as it starts, windrost opens `brush` in
the full-screen console instead, provided that it is installed
(`cargo xtask gestor install brush`).

## Desktop

The desktop is [RustShell](https://github.com/Alttrest/RustShell), built from
[a fork](https://github.com/dcapape/RustShell/tree/mi-os) that uses the windrost programs and does not
contact the Internet unless you ask it to. Its interface is in Spanish, and its settings also offer
English and Turkish.

| Action | Result |
|---|---|
| Windows+X, or the right button on Start | Opens a menu with the system, the network, the terminal, also as administrator, the task manager, the settings, the files, the search and turning the computer off |
| Windows+R | Opens the search panel. What is not found there is run as it is written, such as `cmd /k ver` |
| Windows key | Opens the Start menu, which lists shortcuts and installed programs with windows |
| Alt+Tab | Switches between windows |
| Alt+F4 | Closes the window |
| Ctrl+Shift+Esc | Opens the task manager |
| Click the active program on the taskbar | Minimizes it |
| Click the right edge of the taskbar | Shows the desktop |

- **Pinned programs:** files, terminal, text editor, Rustyard, registry editor and
  [Sanderling](#web-browser), the web browser. The terminal is `brush` if it is installed, and
  otherwise `cmd`.
- **Right-click a desktop icon** to open, cut, copy, compress to `.zip`, delete or rename it (F2),
  create a shortcut or see its properties. On a folder, you can also open a terminal or paste into it.
- **Right-click an empty part of the taskbar** to open the task manager or [its settings](#settings):
  position on the screen, alignment, size, search box, grouping of windows, auto-hide and tray icons.
- **The clock** follows the formats of [the settings window](#settings), where you can also hide it or
  show the seconds. The settings button of the Start menu opens that window.
- **Notification area:** programs that put an icon next to the clock show it there, with its menu and
  its notices. From the fifth one on, they are behind the arrow.
- **The desktop keeps up to date** when another program creates, renames or deletes something in it.
- **Weather** is only requested, from `wttr.in`, if you choose a city.
- Settings are stored in `C:\Users\usuario\AppData\Local\RustShell`, and those of the taskbar in the
  registry.

### Recycle Bin

Files deleted from the desktop go to the Recycle Bin, whose icon is the first one on the desktop and
shows whether it is empty. You can also drop icons on it.

- **Double-click it** to see what it holds and restore it. It opens in arke or, if you have removed it, in
  the windrost folder window.
- **Right-click it** to empty it.

> [!WARNING]
> Commands such as `del`, `rd` and `rm` delete permanently. So does deleting anything from a USB stick or
> from a shared folder, which have no Recycle Bin.

There are no window previews on the taskbar.

### File manager

The pinned "files" icon and the folders of the desktop open in
[arke](compatibility.md#notes-on-specific-applications). It comes with windrost, as if `gestor` had
installed it: `gestor update arke` updates it. If you remove it with `gestor remove arke`, a new ISO does
not bring it back. To have it again, run `gestor install arke`.

windrost also includes a simpler one, `explorer`, without a folder tree or search:

```
explorer C:\folder                 open a folder
explorer /select,C:\folder\file    open its folder with the file selected
```

### Video and music

Video and sound files open with [PlayForge](https://github.com/zheerkhalid/playforge), which is also in
the Start menu and can be opened with `playforge`. To use another program, choose **Open with**.

- The processor decodes and draws the video, so large ones may skip images. In a virtual machine with four
  processors, a film at 1280 × 720 and 30 images per second only skips some at the start. windrost
  starts PlayForge with fast drawing settings, which you can change in **View > Options**.
- Its settings are in `C:\Users\usuario\AppData\Roaming\PlayForge`.
- windrost hands it over to Rustyard, which updates it and removes it like any other of its programs. If
  you remove it, a new ISO does not bring it back. After an update, restart windrost: until then PlayForge
  uses its own settings instead of yours.

### Sound

To find out whether the sound is heard, open `Prueba de sonido.wav`, in the Music folder of the user:
a note on the left, another one on the right, and four on both sides. Without
PlayForge, `.wav` files open with `player`, which shows a box to stop them.

Programs can also record. Until you let them, the microphone of the virtual machine is silent: turn on
**Devices > Audio > Audio Input** in the window of VirtualBox. Any program of windrost can then listen.

### Camera

`camera`, which is **Cámara** in Start, shows what the camera of the computer sees, in Spanish or in English. **Hacer
una foto**, or Enter, keeps a photo in `C:\Users\usuario\Pictures\Camera Roll`. If there are several cameras,
**Otra cámara** goes to the next one. The camera is only on while the window is seen: minimizing it turns it off.

The driver of the cameras does not come with windrost: it is downloaded when there is one, and takes a while the first
time.

## Console windows

Each console program started from a window gets its own console window. The full-screen console stays
in the background.

- The mouse wheel scrolls through up to 3,000 lines of history. Typing returns to the end.
- Drag to select text. Right-click copies the selection, or pastes if nothing is selected.
  Ctrl+Shift+C and Ctrl+Shift+V also work.
- Resizing the window resizes the console, and the program is notified.
- When you close the window, its programs receive `CTRL_CLOSE_EVENT` and have one second to finish.

## Command line

### Windows commands

These are included and can be run from any folder. They accept the most common Windows options and
return the same exit codes.

| Command | What it does |
|---|---|
| `cls`, `clear`, `limpiar` | Clear the screen |
| `dir` | List a folder: `/b`, `/s`, `/w`, `/a`, `/o`… |
| `copy`, `move`, `ren` (`rename`) | Copy, move and rename; `/y` does not ask |
| `del` (`erase`) | Delete files: `/s`, `/q`, `/f`, `/p` |
| `md`, `rd` | Create and delete folders; `rd /s /q` deletes their contents too |
| `type`, `where`, `ver` | Show a file, find a program and show the version |
| `tasklist`, `taskkill` | List and end processes: `/fo`, `/fi`, `/im`, `/pid`, `/t`. `tasklist /m` shows the DLLs each one has loaded, and `tasklist /m d3d11.dll`, which ones use that DLL |
| `findstr` | Search text in files, also with regular expressions: `/s`, `/i`, `/n`, `/r`, `/c:`… |
| `fc` | Compare two files, as text or with `/b` |
| `xcopy`, `robocopy` | Copy whole folders. `robocopy /mir` leaves the second one the same as the first |
| `attrib`, `tree`, `forfiles` | Change attributes, draw a folder tree and run a command for each file |
| `format` | Erase a USB stick and leave it empty; see [USB sticks](#usb-sticks) |
| `tar` | Create and extract `.tar`, `.zip`, `.tar.gz`, `.tar.bz2`, `.tar.xz`, `.tar.lzma`, `.tar.zst` and `.7z`. It asks for the password of a `.zip` or a `.7z` that has one, or takes it from `--passphrase`; `--options zip:encryption=aes256` makes a `.zip` with it. A `.7z` cannot be changed with `-r` or `-u` |
| `certutil` | Digest of a file (`-hashfile`), Base64 and hexadecimal (`-encode`, `-decode`, `-encodehex`, `-decodehex`), certificates and private keys; see [Certificates](#certificates) |
| `clip`, `choice`, `chcp`, `help` | Copy to the clipboard, ask in a `.bat`, show and change the code page of the console (65001, UTF-8, at the start) and list the commands |
| `systeminfo` | Show the system, the processor, the memory and the network cards |
| `setx` | Save an environment variable for the programs that are opened later |
| `sc`, `net start`, `net stop` | Create, start, stop and configure services; see [Services and scheduled tasks](#services-and-scheduled-tasks) |
| `schtasks` | Programs that open on their own at a certain time, when the computer starts or when something happens |
| `net use`, `net share`, `net view` | The folders of other computers, and sharing yours; see [Shared folders](#shared-folders-of-the-network) |
| `sfc`, `secedit` | Find and repair changed system files, and give them their permissions back; see [The folders of the system](#the-folders-of-the-system) |
| `wevtutil`, `eventcreate`, `eventvwr` | Look at the event log, and write in it; see [What has happened](#what-has-happened) |
| `auditpol` | Choose what is noted about who uses the files and the keys |
| `icacls`, `takeown` | Show and change who can use a file, and make it yours; see [Permissions of files](#permissions-of-files) |
| `rundll32`, `regsvr32` | Call a function of a DLL, and register one |
| `sudo` | Do something with the rights of an administrator; see [User Account Control](#user-account-control) |
| `runas` | Open a program with fewer rights; see [Programs with fewer rights](#programs-with-fewer-rights) |
| `reg` | Read and change the registry: `query`, `add`, `delete`, `copy`, `compare`, `export`, `import` |
| `autoria` | Show who created and changed a registry entry. Specific to windrost; see [Registry](#registry) |
| `ipconfig` | Show the network cards, and ask for the address again; see [Network](#network) |
| `netsh` | Change the address, the DNS servers and the name of a card; see [Network](#network). It also changes the [firewall](#firewall) |
| `ping`, `tracert` | Find out whether another computer answers, and the way to it |
| `nslookup` | Ask a DNS server |
| `netstat`, `arp` | Show the connections and the computers nearby. `netstat -s` counts what has been sent and received |
| `route` | Show and change the routes: `print`, `add`, `delete`, `change`. With `-p`, they are kept after restarting |
| `curl` | Download and send files; it is [rsurl](https://github.com/KarpelesLab/rsurl), with the most common options of curl |
| `winget` | Install programs from the Windows catalog; see [winget](#winget) |
| `notepad` | Open the text editor, [notepad0](https://github.com/claudehenchoz/notepad0) |
| `playforge` | Open the video and music player; see [Video and music](#video-and-music) |
| `taskmgr` | Open the task manager, [taskman](https://github.com/aufkrawall/taskman) |

Each one shows its options with `/?`, or with `--help` in the case of `curl` and `tar`. `sort`, `find`
and `timeout` are also there, but only inside `cmd`: see below.

PowerShell, `wmic`, `chkdsk`, `diskpart`, `dism` and `bcdedit` are not available.

The task manager lists, ends and suspends processes, and shows processor, memory, disk and network
usage. It does not show the graphics card or the disk and network usage of each program.

### Certificates

`certutil` shows certificates (`.cer`, `.der`, `.pem` and `.p7b`), checks them, and changes the stores
that programs use:

```
certutil server.cer
certutil -verify server.cer intermediate.cer
certutil -addstore Root company.cer
certutil -store Root "My company"
certutil -delstore Root "My company"
certutil -user -importpfx mine.pfx
certutil -user -exportpfx "My name" copy.pfx
```

- The stores belong to the computer, or to the user with `-user`. `-enumstore` lists them.
- A certificate in `Root` is trusted from then on by the programs that check certificates through
  Windows, also for signed programs, and one in `Disallowed` never is. Only add those of someone you trust.
  When a program is going to add one to `Root`, or delete it, windrost asks you first and shows its name and
  its digest. Only the keyboard and the mouse can answer, not another program.
- Mozilla's root certificates are also in `Root`, and cannot be deleted. To stop trusting one, add it to
  `Disallowed`.
- `curl`, the package manager and the browsers bring their own root certificates, and do not look at
  these.
- `-verify` also asks whether the certificates have been revoked, and says so if there is no way to know.
- `-importpfx` adds the certificates of a `.pfx` or `.p12` file and keeps their private keys, and
  `-exportpfx` makes one of those files. They ask for the password, or take it from `-p`. With
  `NoExport` at the end, an imported key cannot be exported again. RSA and the P-256, P-384 and P-521
  curves are supported.
- `-key` lists the private keys, and `-delkey` deletes one. Deleting a certificate leaves its key.
- The program that made or imported a key can use it. When another one wants to, windrost asks you: always,
  until that program is closed, or no. Exporting a private key is always asked. Say no if you do not know
  why a program wants it.
- A program is known by where its file is, so this does not stop one that changes the files of
  the others. See [what the guardian does not protect from](commands-and-certificates.md#what-it-does-not-protect-from).

### `cmd.exe`

windrost has its own `cmd.exe`, written from scratch, because many Windows programs run commands with
`cmd /c`. It supports:

- The Tab key completes the name of a file or a folder, and pressed again goes to the next one. Shift+Tab goes
  back. After `cd`, `md`, `rd` and `pushd` there are only folders.
- `&`, `&&`, `||`, `|`, redirection and parentheses.
- `if`, and `for` with `/d`, `/r`, `/l` and `/f`.
- `set /a`, `set /p`, `%VARIABLE:~2,3%`, `%~nxi` and, with `/v:on`, `!VARIABLE!`.
- `.bat` and `.cmd` files, with `%1`, `%~dp0`, `goto`, `call`, `shift`, `exit /b` and `setlocal`.
  Save them as UTF-8 if they contain accented characters, or put `chcp` with their code page before
  the lines that have them, such as `chcp 850`.

- `assoc` and `ftype`, to see and change with which program each kind of file is opened.
- `mklink`, with `/d`, `/h` and `/j`.
- `/?`, with the help of each command.

`sort`, `find` and `timeout` are the Windows ones inside `cmd` and in `.bat` files, and the Unix ones
everywhere else. They are in `C:\Windows\System32\cmd-only`.

`date` and `time` show the date and time
but cannot change them. `copy one+two three` does not add the final character 26 that Windows adds
without `/b`.

### Unix commands

`ls`, `cp`, `cat`, `rm`, `sort` and the rest of
[uutils coreutils](https://github.com/uutils/coreutils) are included. So are, written in Rust for
windrost, most of the others that come with Git Bash: there is no need to install it.

| What | Commands |
|---|---|
| `bash` and `sh` | [brush](https://github.com/reubeno/brush), with changes for Windows |
| `git` | [Grit](https://github.com/gitbutlerapp/grit), with changes for Windows. It is not Git for Windows: [what it lacks](compatibility.md#git-and-bash) |
| Text | `awk` (also `gawk`), `less`, `column`, `patch`, `xxd`, `iconv`, `dos2unix`, `unix2dos`, `envsubst` |
| Compressed files | `gzip`, `bzip2`, `xz`, `zcat`, `bzcat`, `xzcat`, `unzip`, and `tar` |
| Others | `cygpath`, `file`, `getopt`, `ps`, `tput`, `which` |

These are installed with `gestor`, all with one command:

```
gestor install grep sed findutils diffutils puressh
```

`bash` and `git` are in `C:\Program Files\Git`, where Git for Windows puts them, so that the programs
that look for them there find them. Claude Code uses that `bash` without any settings.

If you use `bash`:

- `/c/Users` is `C:\Users`, and `/tmp` is the folder of the temporary files. They are
  translated too when they are given to a program, as in Git Bash.

- Write `\` twice or inside quotes, or use `/`: `dir C:/Windows`.
- `type` is a `bash` command that identifies other commands. Use `cat` to show a file.
- `dir` is the Windows command, not the coreutils one.

## Installing software

| Tool | Best for |
|---|---|
| [`gestor`](#gestor-the-package-manager) | Programs selected for windrost, from their official sources |
| [`winget`](#winget) | Portable programs from the Windows catalog |
| [Rustyard](#rustyard) | Browsing programs written in Rust, in a window |
| [Windrost Update](#windrost-update) | Keeping the apps of `gestor` up to date |
| [`msiexec`](#msi-packages) | Windows Installer packages (`.msi`) |

Being able to install a program does not guarantee that it works on windrost.

### `gestor`, the package manager

Besides those of its own catalog, `gestor` has the apps in the list of
[Rustyard](https://github.com/rustyardorg/rustyard), about 450 more. They are listed, installed, updated and
removed with the same commands:

- The list is downloaded from GitHub at most once an hour. Without a network, the last one is used.
- An app that is in both is that of the catalog. Those we have changed, such as Sanderling and Rustyard, are
  always ours, never the originals.
- Those that only have an installer are shown, but `gestor` does not install them. Those written in
  languages that Rustyard marks as experimental are not shown.
- `gestor` warns before installing a project that few people use yet, and does not install what Rustyard has
  withdrawn. `gestor outdated` says if you have one of those.

`gestor` downloads apps from their official sources and installs them in
`C:\Program Files\Gestor`, after asking for [the rights of an administrator](#user-account-control). Its
commands are:

| Command | What it does |
|---|---|
| `gestor list [text]` | List the apps there are and which ones are installed |
| `gestor info <app>` | Show the source, license and latest version |
| `gestor install <app>...` | Install the latest version, or a specific one with `app@version` |
| `gestor run <app> ...` | Run an app, installing it first if necessary |
| `gestor outdated` | List installed apps with a new version |
| `gestor update [app]...` | Update apps |
| `gestor remove <app>...` | Remove apps |
| `gestor check <app>` | List what windrost lacks to run an app |

From Windows, use `cargo xtask gestor <command>`.

- Installed apps are run by the name of their program, such as `rg` or `bat`. Those with windows are
  also in the Start menu. Each one is also recorded in the registry, where the other installers
  record theirs, so it is in [Settings](#settings), in **Aplicaciones**, and removing it there
  runs `gestor remove`.
- Downloads use HTTPS, with certificate validation. The SHA-256 published by GitHub is checked; if an
  old file does not have one, `gestor` warns you.
- If the author does not publish on GitHub, the address and SHA-256 come from the winget repository,
  and only the domain named in the catalog is accepted.
- After installing an app, `gestor` lists the libraries or functions that windrost lacks. The app may
  still work if it does not use them.
- If an installation or update is interrupted, the previous version remains intact. An app that is open
  is not updated: close it first.
- GitHub allows 60 requests per hour without an account. `gestor` stores the answers to use fewer.
- It needs a processor with `RDRAND`. Without it, `gestor` cannot encrypt connections and refuses to
  continue.

It also installs newer versions of what windrost already includes, such as `coreutils`, `notepad0`,
`mesa`, `lavapipe` or `dxvk`, but not vkd3d-proton. Your version takes priority, and removing it restores the original. PlayForge is the exception: Rustyard
updates it.

### Windrost Update

It works like Windows Update, for the apps installed with `gestor`, which include the
[settings window](#settings): it does not update windrost itself. Its
[service](#services-and-scheduled-tasks), `wuauserv`, starts with windrost and looks for new versions every
12 hours. If it is stopped or disabled in `services.msc`, the apps are not kept up to date. What it finds stays pending
until you install it from its window, **Windrost Update** in Start. Only what leaves the apps without updates
asks for [the rights of an administrator](#user-account-control): pausing them, and turning off the automatic
mode. It is in Spanish and in English; here are its
Spanish names:

- **Buscar actualizaciones** looks for them now.
- **Instalar todas** installs what is pending, or only the apps selected in the list. It goes on even if you
  close the window.
- **Instalar las actualizaciones automáticamente** lets the service install them on its own, in the
  background. It is off until you turn it on.
- **Pausar 7 días** stops the searches and the automatic installations for a week.
- **Ver historial** shows what has been installed and what has failed. A double click on a row shows its whole
  text.

Whatever opens the Windows Update page of Windows, `ms-settings:windowsupdate`, such as the button in the
settings of the desktop, opens this window.

An app that is open is left as it is. In automatic mode it is tried again every ten minutes. Everything is
downloaded and checked by `gestor`, with the same rules. If you have not installed any app, the service does
not contact the Internet.

### `winget`

`winget` is [Pinget](https://github.com/Devolutions/pinget), a Rust implementation that understands
the same commands:

```
winget search hexyl
winget install --id sharkdp.hexyl --exact
winget uninstall --id sharkdp.hexyl --exact
```

- It installs programs distributed as a `.zip` or as a portable `.exe`. It cannot install `.msi` or
  `.msix` packages or 32-bit installers. No 64-bit `.exe` installers have been tested.
- windrost reports the Visual C++ package as installed, because it provides `VCRUNTIME140.dll`,
  `MSVCP140.dll` and the libraries that go with them.

### Rustyard

[Rustyard](https://github.com/rustyardorg/rustyard) is a store for programs written in Rust. Open its
window with `rustyard`, or use it from the command line: `rustyard install hexyl`.

windrost includes [a modified build](https://github.com/dcapape/rustyard/tree/mi-os), identified by
version numbers such as `0.55.0-mios.1`. An automated job checks daily for new Rustyard versions,
applies the changes and publishes the result. These builds are not tested on windrost before they are
published. The changes are:

- Shadows are no longer drawn repeatedly over themselves when part of the window is repainted.
- "Open" works with programs installed from an `.msi`. This has been proposed to the authors in
  [PR 702](https://github.com/rustyardorg/rustyard/pull/702).
- It updates itself from the modified build. The program catalog is still the official one.
- To remove a program installed from an `.msi`, it opens the `msiexec` list.

Rustyard and what it installs are in `AppData\Local\rustyard`, in your folder, so it does not need
[the rights of an administrator](#user-account-control). `C:\Program Files\Rustyard` is a link to it.

Update it with `rustyard update rustyard` or, if you installed it with the package manager, with
`gestor update rustyard`. The included copy stays updated after a restart, unless you start an
ISO that contains a different version.

### Web browser

The browser of windrost is [Sanderling](https://github.com/sanderlingbrowser/sanderling), written in Rust
on top of Servo. It comes with windrost, as if `gestor` had installed it, and is pinned to the Start menu
and the taskbar. If you remove it with `gestor remove sanderling`, a new ISO does not bring it back. To
have it again, open it from the taskbar, which offers to install it, or run `gestor install sanderling`.

It opens Internet addresses and `.html` files, unless another program is registered for
them. In a terminal, `start https://example.com` and `start page.html` do the same. It is an early preview: do not use it for banking, passwords or anything private.

It is [our build](https://github.com/dcapape/sanderling/tree/mi-os), identified by version numbers such
as `0.1.0-preview.30-mios.1`. The changes are:

- The first time, it opens maximized if the screen is small. Later it opens as you left it, like
  the original.
- **Web pages run in the sandbox** of the browser from windrost 0.3.0 on. In earlier versions, a malicious
  page that takes over the engine can reach everything you can. The settings of the browser say whether it
  is on.
- It does not count its users and does not update itself. Use `gestor update sanderling`.

Heavy pages need a lot of memory: a YouTube video takes over 1 GB. If the memory runs out, the browser
closes. `cargo xtask run` gives the virtual machine 2 GB.

### `.msi` packages

`msiexec` opens automatically with `.msi` files:

```
msiexec /i app.msi                      install, or offer to remove it if already installed
msiexec /i app.msi /qn PROPERTY=value   install without windows
msiexec /x {product code}               remove
msiexec /p update.msp                   apply a patch
msiexec /i app.msi /l*v log.txt         write a log
msiexec                                 list installed products
```

- It copies files, writes to the registry, creates shortcuts, environment variables and file types,
  replaces earlier versions and checks the package conditions and the free space.
- If the package is for the whole computer, it asks for
  [the rights of an administrator](#user-account-control) after you say that you want to install it. If it is
  only for you, it does not.
- If something fails or you cancel, it undoes the changes. It returns the Windows exit codes.
- It never replaces a file that already exists in `C:\Windows`.
- It does not show the package's own windows. To choose the folder, set its property, usually
  `INSTALLFOLDER` or `INSTALLDIR`.
- It runs the custom actions that are programs or 64-bit DLLs, also when the program is removed. It does
  not run those that are scripts or 32-bit DLLs, except those of WiX that only run a command, and it
  does not register fonts or COM objects. If the package contains any, it tells you which ones at the
  end.
- Patches (`.msp`) have to bring whole files. Those that only bring the differences are rejected.
- Environment variables are saved in the registry. Programs opened afterwards from the desktop receive
  them; the consoles that were already open do not, as on Windows.
- Only one thing is installed at a time.
- A copy of the package is kept without its files, so you need the `.msi` file, where it was, to install
  it again or to add a feature.

## Settings

`configuracion` opens the settings window. Changes are applied as soon as you choose
something, except the addresses, the proxy and the page file, which have a **Guardar** button:

| Page | What it has |
|---|---|
| `configuracion hora` | The [time zone](#time-zone), daylight saving time, the clock of the taskbar and [Internet time](#internet-time) |
| `configuracion región` | Country, language of the formats, first day of the week, and how dates and times are written |
| `configuracion números` | Decimal and thousands separators, digits, groups, negative numbers, lists and measures |
| `configuracion moneda` | Symbol, position, separators and digits of the amounts of money |
| `configuracion red` | State of each [network](#network) card, its name, and turning it off and on. **Copiar** copies it as text |
| `configuracion wifi` | Turning [wifi](#wifi) on and off, and the networks around and those that are known |
| `configuracion ipv4`, `configuracion ipv6` | Address, gateway and DNS servers, automatic or chosen by you |
| `configuracion proxy` | Proxy server and its exceptions |
| `configuracion bluetooth` | Turning [Bluetooth](#bluetooth) on and off, and the paired devices |
| `configuracion pantalla` | Brightness, resolution and orientation of the screen. A new resolution goes back by itself after 15 seconds unless you press **Conservar** |
| `configuracion luz` | Night light: how warm it is, and the hours it turns on and off |
| `configuracion tono` | A tint for the whole screen, for reading with less contrast |
| `configuracion personalización` | [Themes](#themes): choosing one by how it looks, saving how everything looks now, and deleting it |
| `configuracion fondo` | What is behind the icons: a picture, a plain color or the pictures of a folder by turns, and how they fit the screen |
| `configuracion colores` | Light or dark, for the taskbar and Start and for the programs, and the accent color: one of those shown, another one with the **+**, or that of the background |
| `configuracion escritorio` | Showing the icons and the extensions of the files, the size of the icons and their order |
| `configuracion inicio` | Whether Start shows what is playing. Without it, more programs fit |
| `configuracion puntero` | Size and color of the pointer, and a `.cur` or `.ani` file for each shape |
| `configuracion barra` | The taskbar: position, alignment, size, search, grouping of windows, small icons, auto-hide and which icons it shows |
| `configuracion sonido` | Volume, balance, mute and mono sound, and a test sound. The settings button of the sound panel opens this page |
| `configuracion programas` | The volume of everything and of each program that is using the sound. **Restablecer** puts all the programs back |
| `configuracion idioma` | The languages programs show their texts in, in order |
| `configuracion teclado` | How long a key takes to repeat and how fast it does, with a field to try it |
| `configuracion distribuciones` | The keyboard layouts you type with, and which one goes first |
| `configuracion accesibilidad` | Sticky keys, filter keys and a sound for the lock keys |
| `configuracion ratón` | Speed of the pointer, main button, lines of the wheel and time of the double click. With a touchpad, also its own speed |
| `configuracion aplicaciones` | Those that are installed, with their version, what they take up and when they were installed. **Desinstalar** opens the uninstaller of each one |
| `configuracion sistema` | The memory, and the [page file](#page-file): its size, or having none |
| `configuracion acerca` | Version, processor, memory and disk. **Copiar** copies them as text |

The Windows names, such as `configuracion ms-settings:about`, are also valid.

In the window, the pages are in a tree. Pressing one shows those inside it, and closes the others. The box
above it, which is also reached with **Ctrl+F**, leaves only the pages that have what you write, with or
without accents: `resolución` finds **Pantalla**. **Enter** opens the first one and **Esc** shows all of them
again.

The program is [Windrost Settings](https://github.com/dcapape/windrost-settings), which has its own
repository because it is also for Windows 10 and 11. On Windows it changes the settings of that
computer.

It comes with windrost, as if `gestor` had installed it: `gestor update configuracion` or
[Windrost Update](#windrost-update) updates it, without waiting for a new ISO. If you remove it with
`gestor remove configuracion`, the version that came in the ISO opens instead, so there are always
settings.

Formats start as they are written in Spain, and can be changed to those of more than 180 other
languages and countries. Programs notice the change without being reopened.

The languages come from the Windows computer windrost was built on. The ones with letters that the
windrost fonts do not have, such as Arabic or Chinese, are not included, nor are other calendars.

### Themes

A theme keeps the background, the colors and the pointer together. There are two that cannot be deleted,
**Claro** and **Oscuro**. The others are `.theme` files, like those of Windows, in
`C:\Users\usuario\AppData\Local\Microsoft\Windows\Themes`. One of Windows that is copied there also
appears with them: its pictures and pointers have to be where it says, and its sounds are not used.

The programs that say they know how to be dark change at once: the desktop, the settings, `regedit`,
the firewall, the console and the questions of the system. The others stay light, as on Windows.

The pictures that windrost brings are in `C:\Windows\Web\Wallpaper\Theme1`. **Siguiente fondo**, in the menu
of the desktop, changes the picture when they take turns.

### Wifi

Only one real wifi card has been tried yet; [Compatibility](compatibility.md#wifi) says which ones have a
driver. With one:

1. Open `configuracion wifi`, choose a network and press **Conectar**.
2. Write its password. windrost only remembers the network if it is right.

From then on it connects by itself. **Desconectar** leaves it until you press **Conectar**, and
**Olvidar** also forgets the password. **Red oculta** is for the networks that do not say their name.

The same can be done with `netsh wlan`: `show networks` lists the networks, `connect name=Casa` goes into
one that is known and `show profiles name=Casa key=clear` shows its password. `netsh wlan` alone lists
all that it can do.

### Bluetooth

windrost uses the Bluetooth adapter that you give to the virtual machine: with it on, choose the adapter
in **Devices > USB** of the VirtualBox window. While windrost has it, Windows does not.
[Compatibility](compatibility.md#usb-and-bluetooth) says which ones work.

1. Open `configuracion bluetooth` and press **Agregar dispositivo**.
2. Put the device in pairing mode. When it appears in the list, press **Emparejar**.
3. If a number is shown, type it on the device, or check that it is the same one there.

From then on, the device connects by itself when it is turned on. **Desconectar** leaves it alone until
you press **Conectar**, and **Quitar** forgets it. Other devices can find windrost only while that page is
open.

With an adapter, the taskbar has an icon for it: blue if something is connected, and gray if Bluetooth is
off. Pressing it shows a menu to turn Bluetooth on and off, and to connect or disconnect the paired
devices. `configuracion barra` can hide the icon.

### Language of the programs

Each program uses the first of your languages that it has, when it is opened again. The desktop has
Spanish, English and Turkish. `firewall.exe`, `fontview.exe`, `viewer.exe` and `osk.exe` have Spanish and English, and use English if you have neither. The rest of the texts of windrost itself, such as those of the commands and the buttons of the messages,
are only in Spanish.

### Keyboard

There are 129 layouts, which also come from the Windows computer windrost was built on. The ones with
letters that the windrost fonts do not have, such as Arabic, are not included.

With more than one, `Alt+Shift` and `Windows+Space` go to the next one, for all the programs at once. The
taskbar shows the one in use, such as `ESP`, and a click changes it. The order, the repetition and
the sticky and filter keys are kept between restarts.

Input methods for Chinese, Japanese and Korean are not available.

## Touch screens

A touch screen that is connected by USB works as soon as it is plugged in, and so do several at a time. Those of
laptops and tablets, which are connected through I2C, work if the controller is that of an AMD processor or one
of Intel that is a PCI device. The screen has to be one of those that say where each finger is as HID asks, which is
what Windows needs too.

The programs that know what to do with fingers get each one as it is. The others get a mouse:

| With | Result |
|---|---|
| A tap | A click. Two in a row, a double one |
| A finger that moves | Drags from where it was put |
| A finger that stays still, or a tap with two | A click of the right button |
| Two fingers that move | Scroll, and what is on the screen goes along with them. Sideways, nothing |
| Two fingers that come apart or together | Zoom, as the wheel does with Ctrl |

The driver is the service `TabletInputService`, and not a part of the kernel. To do without the touch
screen, stop it: `sc stop TabletInputService`.

The question about the rights of an administrator can be answered with a finger too.

Those through I2C have only been tested with made-up ones: if yours does not work, this is why it may be:

- Its controller is that of the small Atom processors of 2013 to 2016, or is not among the PCI devices of the computer.
- The firmware only decides its address when the computer starts.

## On-screen keyboard

`osk`, which is "Teclado en pantalla" in Start, types in the window that you are using, with the mouse or with
the fingers. Opening it again closes it.

- The keys show what the layout in use types, also with Shift and AltGr, and they change with it. The one on
  the bottom right goes to the next layout.
- Shift, Ctrl, Alt, AltGr and the Windows key stay pressed for the next key. Press one twice in a row to lock it,
  and once more to release it.
- The other keys repeat while they are held, as fast as you have chosen for the real keyboard.
- `Fn` changes the numbers for F1 to F12, and the arrows for Home, End, Page Up and Page Down.
- It is moved by the strip on top, where there are also a button that changes its size and the one that closes
  it. It follows the light or dark theme and the accent color.
- It also types in the windows of an administrator, but it cannot answer the question about those rights: use a
  finger, the mouse or a real keyboard for that.

## Fonts

`fontview`, which is "Fuentes" in Start, shows the fonts of the system and what each one has. It also
opens with a double click on a `.ttf`, `.otf` or `.ttc` file.

| Tab | What it shows |
|---|---|
| Muestra (Ctrl+1) | A text, which you can change, in the size you choose and in eight more, and the alphabet |
| Caracteres (Ctrl+2) | All the characters of the font, by Unicode blocks. Typing one goes to it, and a double click or Ctrl+C copies it |
| Detalles (Ctrl+3) | Who made it, its license, its file, the blocks it covers and its OpenType features |

- **Every letter is drawn from the font file.** If the font does not have one, you see that it is
  missing. The rest of the programs take it from another font.
- Ctrl+F looks for a family, also by the font of Windows it stands for, such as `calibri`. In the
  list, left and right change the style.
- Ctrl++ and Ctrl+-, or Ctrl and the mouse wheel, change the size of the sample.
- **To install a font,** open its file and press "Instalar…". It needs the rights of an administrator.
  Copying the file to `C:\Windows\Fonts` does the same. The programs that were already open see it when
  they are opened again.
- **To remove it,** use "Quitar del sistema…" in the Archivo menu. Those that come with windrost cannot be
  removed, because it puts them back at startup.

### The font pack

All of them are free, under the [SIL Open Font License](https://openfontlicense.org), and any program can
use them. The license of each one is in `C:\Windows\Fonts\Licenses`.

| For | Families |
|---|---|
| Documents made on Windows | Carlito, Caladea and Gelasio, which are given to whoever asks for Calibri, Cambria and Georgia |
| Long texts | Alegreya Sans, Crimson Text, Gentium Plus, which also has phonetics, Greek and Cyrillic, and IM FELL English, with types of the 17th century |
| Reading with low vision | Atkinson Hyperlegible, of the Braille Institute |
| Code and scripts | IBM Plex Mono and Courier Prime |
| Headlines and signs | Bebas Neue, Abril Fatface, Lobster and UnifrakturMaguntia, which is blackletter |
| Notes | Comic Neue and Patrick Hand |
| Old screens | VT323, of the DEC terminals, and Press Start 2P, of the arcade games |

## Pictures and videos

`viewer`, which is "Visor de imágenes" in Start, opens with a double click on a picture. It shows only the
picture, and the arrows go to the others of its folder, in the order of their names and with the videos among
them.

| Key or mouse | What it does |
|---|---|
| Left, Right | The previous one and the next one. Home and End go to the first and the last one |
| Wheel | Zooms where the pointer is. `+` and `-` do it in the middle |
| Drag | Moves a picture that is larger than the window |
| `0`, `1` | The whole picture, and its actual size |
| Space | Stops an animation or a video, and goes on |
| Up, Down, `M` | The volume of a video, and its sound on or off |
| `T` | Light or dark mode. Until you choose one, it is that of the system, and the menu goes back to it |
| F11, Enter, double click | The full screen. Esc leaves it, and closes the window if it is not in it |
| Right button | The menu with all of this, and Ctrl+O to open another file |

- **Pictures:** JPEG, PNG, GIF, BMP, TIFF and ICO, and the animations of GIF and APNG. They are opened by
  GDI+. Photos are turned as the camera says. There is no WebP, HEIC or AVIF, because windrost has no codec for
  them, and of a TIFF only the first page is seen.
- **Videos:** MP4, MOV, 3GP, MKV, WebM and AVI, with the codecs of Media Foundation. A double click still
  opens them with PlayForge, unless you remove it or choose the viewer in "Open with".

## Registry

Programs can read and write `HKEY_LOCAL_MACHINE`, `HKEY_CURRENT_USER`, `HKEY_CLASSES_ROOT` and
`HKEY_USERS`. Changes are visible to other programs immediately and are kept between restarts.

Unlike Windows, windrost records **when each key and value was created and last changed, and by which
program and user**.

- `regedit` opens the registry editor, after asking for
  [the rights of an administrator](#user-account-control). It shows that information in columns you can sort by.
  `regedit /s file.reg` imports without asking, and `regedit /e file.reg [key]` exports.
- `.reg` files are compatible with Windows in both directions. They do not contain authorship:
  imported entries belong to whoever imports them.
- `autoria` shows the same information on the command line:

| Command | What it shows |
|---|---|
| `autoria HKCU/Software/Arke` | A key and its values; with `/s`, its subkeys too |
| `autoria HKCU/Software/Arke /v Width` | A single value; with `/ve`, the default one |

Each program records its own changes, so this is useful for guidance but is not proof against a
program that lies. There is no change history, and deleting an entry deletes its information.

Programs without the rights of an administrator can change what belongs to the user
(`HKEY_CURRENT_USER`) and read the rest.

The registry is stored in `C:\Windows\System32\config`, as a journal: an interrupted write only loses
that change. A power cut can lose the last second, except for what a program saved with
`RegFlushKey`. To empty the registry, delete those files while no program is open.

Not supported: links between keys, `HKEY_CURRENT_CONFIG` and performance data.

## User Account Control

The user is an administrator, but, as on Windows, **programs are opened without the rights of one**. They
can change your files and your settings, and not Windows, the installed programs, the root of `C:`, what
the registry has for the whole computer, the network, the firewall or the time.

When a program needs those rights, the screen goes dark and windrost asks. The question says which program it
is, who signs it and where it is; **Mostrar más detalles** adds its folder and its arguments. While it is on
the screen, no program can answer it, cover it or see what is typed.

| To open | How |
|---|---|
| A program that always needs them | Open it: its manifest asks for them, as in the registry editor |
| Any other one | Right button, **Ejecutar como administrador** |
| A command, from a console | `sudo command`. It opens in a window of its own; with `-D`, in this one, but nothing can be typed in it |
| A whole console | `sudo cmd` |

- `gestor` and `msiexec` ask when they install, update or remove something for the whole computer. What
  a package installs only for you, and what Rustyard installs, does not need it.
- Settings asks when saving the addresses of the network or the page file, or changing the Internet time. The time zone does
  not need it.
- `netsh`, `route`, `ipconfig /renew` and `w32tm` say that they need it, and `reg` and `setx /m` that access
  is denied. Put `sudo` in front.
- `UserAccountControlSettings` chooses whether to ask with the screen dark, to ask without it, or never to
  ask. With the last one, **any program can change the computer without you noticing**.

It protects the system and what other programs keep apart, not your files: a program without those rights
can still read and change them, and also the programs that are in your folder, such as those of Rustyard.

An account that is not an administrator is asked for the name and the password of one that is.

### Programs with fewer rights

A program can be opened with even less, so that it cannot change your files either:

```
runas /trustlevel:0x10000 "program.exe with arguments"
```

- `0x10000`, confined: it can only write in `AppData\LocalLow` and in its temporary folder,
  `AppData\Local\Temp\Low`. Many programs do not expect this and fail to save their settings.
- `0x20000`, basic user: what programs have when nobody asks for anything else. It is useful from a console
  of an administrator.

Both open in a console of their own if they need one. What they open has the same limits, and they
cannot touch the programs that have more rights nor change the firewall. They can still read all your files and use the
network. `runas /showtrustlevels` lists the levels.

### Permissions of files

Each file of `C:` can say who can read it, change it, run it or delete it, and what is inside a folder
inherits it. They are the ones of Windows. **Propiedades** in the menu of a file or a folder shows them in the
page **Seguridad**: whose it is and, for each user or group, what is allowed and denied. **Editar** changes the
owner and the rules, one by one, and stops inheriting them. If its button has a shield, it asks for the rights of an
administrator. The page **Acceso efectivo** says what a user or a group ends up being able to do, with all the
rules of the file added up, and which rights the folder gives besides: see [Protecting a file](#protecting-a-file).

With several files and folders chosen, **Propiedades** adds up their size, and changes the attributes and the
permissions of all of them. If their permissions differ, **Editar** asks first, and leaves them all the same.

`icacls` does the same with commands, and can also reach everything inside a folder:

```
icacls notes.txt
icacls notes.txt /deny Everyone:R
icacls "C:\Program Files\Game" /grant Users:(OI)(CI)M
icacls notes.txt /reset
takeown /f folder /r /d y
```

- The names that matter are those of the accounts and groups of the computer, `Administrators`, which only counts for
  the programs with the rights of an administrator, `SYSTEM`, `Users` and `Everyone`. See [Accounts](#accounts).
- As long as nobody changes them, everything is as described in
  [User Account Control](#user-account-control).
- If you lock yourself out of something, `takeown` from a console of an administrator gives it back to you,
  and `icacls /reset` leaves it as it was.
- They cannot be changed in the few files that windrost itself depends on, such as `kernel32.dll`, nor in
  USB sticks and other drives.

#### Protecting a file

**Removing the right to delete a file is not enough.** As in Windows, one of these two is enough to delete, move or
rename it:

- **Eliminar** (`DE`) in the file, or
- **Eliminar subcarpetas y archivos** (`DC`) in the folder where it is. It is part of **Control total**, which you
  have in your own folders, such as the desktop. It counts even if the file denies everything.

So both have to be denied. Put what you want to protect in a folder of its own, and deny both there:

```
mkdir %userprofile%\Desktop\Protected
icacls %userprofile%\Desktop\Protected /deny usuario:(OI)(CI)(DE,DC)
```

What is in it, and what you put in it later, can be read and changed, but not deleted, moved or renamed. To undo it:

```
icacls %userprofile%\Desktop\Protected /remove:d usuario
```

- **What you move there with `move` is not protected**: it keeps the permissions that it had. What you copy, or move
  with Explorer, is. For the rest: `icacls %userprofile%\Desktop\Protected\* /reset`.
- **Whoever can write in a file can also empty it.** To keep what it has, deny writing too:
  `/deny usuario:(OI)(CI)(DE,DC,WD,AD,WEA,WA)`. Then nothing can be put in the folder either.
- **The folder itself can still be moved or renamed**, with everything inside, because the folder where it is lets
  it. It cannot be deleted while there is something in it that cannot be.
- It is a protection against mistakes and programs, not against you: the owner of a file can always change its
  permissions back, and an administrator can take it.
- Denying `(DE)` is not the same as denying `D`: without the parentheses, `icacls` also denies what programs need to
  open the file, as on Windows, and it cannot even be read.
- The page **Seguridad** warns when you can delete a file only because of its folder, and **Acceso efectivo** says
  which rights come from there.

### The folders of the system

`C:\Windows`, `C:\Windows\System32`, `C:\Program Files` and `C:\Program Files (x86)` belong to
`NT SERVICE\TrustedInstaller`, as in Windows, and so do the files that windrost brings. An administrator can put
other files in them, but has to take a folder before changing its permissions, and one of those files before
changing, renaming or deleting it. In the window, write `Administrators` as the owner. With commands:

```
takeown /f C:\Windows /a
icacls C:\Windows /grant Users:(OI)(CI)M
```

**This can leave windrost unusable, or let any program change the system.** To give all of them the
permissions that they had:

```
secedit /configure /cfg %windir%\inf\defltbase.inf /db defltbase.sdb
```

And to find the files that are not as windrost brought them:

```
sfc /scannow
```

Those files are repaired when the computer starts, whether you have run `sfc` or not.

If you can no longer read `C:\Windows`, `C:\Windows\System32` or `C:\Program Files`, or change your own folder,
restart: windrost gives that folder its original permissions back when it starts. It does the same with each of its
own files that you cannot read, but not with those that other programs have put there.

## Accounts

windrost comes with one account, `usuario`, without a password, and goes straight into the desktop. If you create another
one, or give it a password, it asks who signs in when it starts.

`lusrmgr.msc` shows the accounts and the groups of the computer in a window like the one of Windows, in Spanish or in English.
It can be looked at without being an administrator; to change something, it offers to open again with
[those rights](#user-account-control).

- **Usuarios**, **Usuario nuevo** creates an account. It is an ordinary one: it can use the programs and its own
  folder, but not change the computer. To make it an administrator, add it to the group `Administrators` in
  **Propiedades**, **Miembro de**.
- The panel on the right, the menu **Acción** and the right button also set its password, change its name, disable it and
  delete it. Deleting one does not delete its folder in `C:\Users`.
- **Grupos** has the groups, with who is in each one. They are for giving [permissions](#permissions-of-files) to
  several accounts at once.
- There always has to be an administrator who can sign in. `usuario` can be disabled, but not deleted.

| Command | What it does |
|---|---|
| `net user`, `net user ana` | The accounts, and what is known of one |
| `sudo net user ana * /add` | Create one, asking for its password |
| `sudo net user ana *` | Change its password |
| `sudo net user ana /active:no` | Disable it |
| `sudo net user ana /delete` | Delete it |
| `sudo net localgroup Administrators ana /add` | Make it an administrator |
| `runas /user:ana cmd` | Open a program as that account, after asking for its password |
| `shutdown /l` | Sign out |

Each account has its files, its settings and its keys, and cannot see those of the others. An administrator can, with
`sudo`. Only one can be signed in at a time: signing out closes its programs. Rustyard and the media player
are only installed for `usuario`.

If `usuario` has no password, anyone who uses another account can also come in as `usuario`, or say yes in its name when
windrost asks for an administrator. Before giving an account to someone else, give `usuario` a password.

Signing out also empties the clipboard. Services go on, and the scheduled tasks of an account only run while it is the one that is
signed in.

From this version on, the settings of each account are kept apart. An older windrost on the same disk does not
find those of `usuario`, so there is no going back to one without losing them.

A password does not encrypt the disk: whoever takes the disk, or starts the computer with something else, can read it.

## Services and scheduled tasks

Services are programs that work without a window, and that can start with the computer. Installers create
them, and `sc create` too.

`services.msc`, or **Servicios** in Start, shows them in a window like the one of Windows, in Spanish or in
English. The buttons above, the menu **Acción**, the panel on the right and the right button start, stop,
pause and restart the chosen one. **Propiedades**, or a double click, also changes how it starts, who it runs
as and what is done if it fails. It can be looked at without being an administrator; to change something, it
offers to open again with [those rights](#user-account-control).

`taskschd.msc`, or **Programador de tareas** in Start, shows the scheduled tasks: when each one starts, how
the last time went and which programs it opens. **Crear tarea** makes one that opens a program at a time, at
startup, when you log on, when the session is locked or when an event is written in the log. The panel on the right runs,
ends, disables, exports and deletes the chosen one. **Propiedades** changes it, and shows its history. The folders
are made and deleted there too.

Win+L locks the session. If your account has a password, it asks for it; otherwise, a key or a click unlocks it.

Ctrl+Alt+Supr shows a screen that belongs to the system: no program can see those keys. It locks
the session, signs out, changes the password, opens the Task Manager, restarts and turns off. Esc closes it.

| Command | What it does |
|---|---|
| `sc query`, `net start` | The services that are running. `sc query state= all` shows all of them |
| `net start name`, `net stop name` | Start or stop one, and wait for it |
| `sudo sc create name binPath= "C:\folder\program.exe" start= auto` | Create one that starts with the computer |
| `sudo sc delete name` | Delete it |
| `schtasks /create /tn Copy /tr "C:\folder\copy.bat" /sc daily /st 21:00` | Open a program every day at nine in the evening |
| `schtasks /create /tn Warn /tr "C:\folder\warn.bat" /sc onevent /ec System /mo "*[System[EventID=7000]]"` | Open a program when a service does not start |
| `wevtutil qe System /c:5 /rd:true /f:text` | The last five things that have happened |
| `sudo sc create name type= kernel binPath= C:\folder\driver.sys`, `sudo sc start name` | Load a Windows driver. Those of a device are installed in the [Device Manager](#device-manager). One that fails stops the computer: see [Compatibility](compatibility.md#system-limitations) |
| `schtasks /query`, `schtasks /run /tn Copy`, `schtasks /delete /tn Copy` | Show the tasks, run one now and delete it |

A task that needs the rights of an administrator, or that opens when the computer starts, can only be created
by one: put `sudo` in front.

## Device Manager

`devmgmt.msc`, or **Administrador de dispositivos** in Start, shows the hardware of the computer in a window
like the one of Windows, in Spanish or in English. A device with a yellow mark has a problem, or windrost has no
driver for it; **Propiedades**, or a double click, says which one, with the number that Windows gives it. The page
**Eventos** has when it was configured and each time that it has started or failed.

The menu **Ver** also shows the devices by what they are plugged into, the interrupts, the memory and the ports
that each one uses, and the hidden devices. **Buscar cambios de hardware** looks again, although what is plugged
in or unplugged by USB appears and disappears on its own.

**Deshabilitar dispositivo** stops using one until it is enabled again, also after restarting. It can be done with the
network card, the sound card, the USB controllers and what is plugged into them, except a keyboard. A stick with a file
open has to be closed first.

Most drivers are part of windrost: they are updated with it, and they cannot be uninstalled. A PCI or USB device for which
windrost has none can be given one of Windows, with **Actualizar controlador**: the best one of those already added, that
of a folder with its `.inf`, or the one that you choose in a list of those that are good for it. Then it can also be
disabled and uninstalled, and **Revertir controlador**, in its properties, goes back to the one that it had before. All
of that needs an administrator.

If a driver is not signed by someone who is trusted, or its files have been changed, windrost says so and asks before
adding it. Say yes only if you trust whoever gave it to you: a driver can do anything to the computer. **Firmante
digital**, in the properties, says who has signed the one that a device has.

| Command | What it does |
|---|---|
| `pnputil /enum-devices /problem` | The devices that do not work |
| `sudo pnputil /disable-device "ID"`, `sudo pnputil /enable-device "ID"` | Disable a device and enable it, with the ID that `pnputil /enum-devices` gives |
| `sudo pnputil /add-driver C:\folder\driver.inf /install` | Add a driver, and install it where it is good |
| `pnputil /enum-drivers` | The ones that have been added |
| `sudo pnputil /delete-driver oem0.inf /uninstall` | Remove one, also from the devices that have it |

Many drivers of manufacturers do not work yet: see [Compatibility](compatibility.md#system-limitations). One
that fails stops the computer, even if it is signed. If that happens when it starts, the device is left
stopped the next time.

## What has happened

`eventvwr`, or **Visor de eventos** in Start, shows the event logs: what windrost, the services and the programs have
written down. On the left are the logs, in the middle the events of the chosen one, and below what the event says.
**Filtrar registro actual** leaves only some of them, by their level, date, source or number. **Guardar eventos como**
writes them in a file, which can be opened again there. A double click opens an event, with its XML.

The log of security needs [the rights of an administrator](#user-account-control), and so does clearing any of them.

To know who uses a file or a folder:

1. Say that files are audited: `sudo auditpol /set /subcategory:"File System" /success:enable /failure:enable`.
   For what is refused, as on Windows, `/subcategory:"Handle Manipulation" /failure:enable` is needed too.
2. In its properties, **Seguridad**, **Editar**, **Auditoría**, add who and what is to be noted. For a key it is in the
   permissions of `regedit`. It takes the rights of an administrator.
3. Look at the log **Seguridad** in the event viewer. `sudo auditpol /clear /y` stops it.

## Shared folders of the network

| Command | What it does |
|---|---|
| `net view \\computer` | What another computer shares |
| `net use z: \\computer\folder * /user:name` | Use one of its folders as the drive `Z:`. The `*` asks for the password |
| `net use z: \\computer\folder * /user:name /savecred /persistent:yes` | The same, and the drive is there again after a restart |
| `net use`, `net use z: /delete` | Show the ones in use, and stop using one |
| `sudo net share Photos=C:\folder` | Share a folder of yours. With `/grant:Everyone,read` it can only be read |
| `net share`, `sudo net share Photos /delete` | Show those that you share, and stop sharing one |

- To share folders, `usuario` needs a password, which the other computers will ask for: `sudo net user usuario *`.
  It is also the one to sign in from then on, and changing one changes the other. Disabling `usuario` takes it away. When sharing the first one, the firewall gets a rule that lets in the computers that are
  near, unless there is already another one for port 445.
- The other computer is written with its address, or with its name if the network knows it.
- Paths such as `\\computer\folder` can also be used directly, once `net use` has given the password.

## Disk

Drive `C:` is the file `vm/disco.vhd`, a 4 GB NTFS disk (those of earlier versions stay FAT32). windrost formats it the first time and keeps
its system files up to date. It notes down the files that it puts, in
`C:\Windows\System32\config\files.txt`, and deletes those that a newer ISO no longer brings. It does
not delete anything else.

| Folder | Contents |
|---|---|
| `C:\Windows` | The system: libraries in `System32`, those that draw in 3D in `Graphics`, Unix commands in `Unix` and fonts in `Fonts` |
| `C:\Program Files\Gestor` | Apps installed with `gestor`, and their commands in `bin` |
| `AppData\Local\rustyard`, in the folder of the user | Rustyard, and the programs that it installs in `apps` |
| `C:\Program Files\Pinget` | Pinget, which is `winget` |
| `C:\Program Files\Git` | `bash`, `sh` and `git` |
| `C:\ProgramData` | What is shared by all users, such as the shortcuts of the Start menu |
| `C:\Users\usuario` | User files: `AppData`, `Documents`… Some programs install themselves in `AppData` |
| `C:\Temp` | Temporary files. windrost does not empty it |
| `C:\Pruebas` | Only in test machines, or for a program started with `cargo xtask run` |

On disks from earlier versions, windrost moves `C:\Apps` and the folder of Rustyard the first time it
starts, and leaves links in the old places.

If your disk is smaller, from an earlier version, `cargo xtask run` copies its contents to a 4 GB one
and keeps the original with its size in the name, such as `vm/disco-1024.vhd`. You can delete it once
you have checked that everything is there.

To start from scratch, turn off the machine, remove the disk in VirtualBox (File > Tools > Media) and
delete the file.

### Other disks

windrost only uses a disk that it has formatted itself, and only formats those that `cargo xtask` makes, which
carry the permission inside. It does not write on any other one, even if it is blank, and says at startup
«Disco: no es de windrost ni trae permiso para darle formato: no se toca». Without a disk of its own there
is no `C:`, and the desktop does not open.

For a machine of your own, make its disk with:

```
cargo xtask disk C:\folder\disk.vhd
```

Or install windrost on a whole disk, as follows.

### Installing it on a disk

> [!WARNING]
> Installing **erases the whole disk** that you choose. For now it is only done in virtual machines: on a
> real computer, the installer shows the disks and refuses to write on any of them.

The menu of `target/windrost-livecd.iso` has a second entry, «Instalar windrost / Install windrost», which
waits for you for five seconds. Afterwards the disk starts by itself, without the ISO. The machine needs:

- UEFI, without Secure Boot. In VirtualBox: **Settings > System > Enable EFI**.
- A SATA, NVMe, VirtIO or IDE disk of up to 2 TB, with sectors of 512 bytes. The installer says how much it
  needs: about 3 GB. More is better, because `C:` is what is left.
- 4 GB of memory, because the ISO is read whole.

It is used with the keyboard:

1. Choose Spanish or English.
2. Look at the list: each disk with its model, its serial number if it says it, its size and what it has. None
   is chosen beforehand, even if there is only one.
3. Type the number of yours. It says again which disk it is and what is going to be lost.
4. Type `ERASE` (`BORRAR` in Spanish), in capital letters. Until then nothing has been written; anything
   else goes back to the list.
5. When it ends, take out the ISO and press Enter.

If the power is cut or something fails halfway through, the disk does not start, and the list shows it as an
unfinished installation: install again. Nothing is written on the other disks, neither while installing nor
afterwards: the installed system only uses its own partition, which it looks for by its identifier.

The disk is left with a GPT table and two partitions: one of 512 MB for the firmware, with Limine and the
kernel, and that of `C:`, with NTFS. Sharing a disk with Windows or any other system is not possible.

Neither a newer ISO nor Windrost Update changes the kernel of an installed system. To have a newer one you have
to install it again, which erases everything. The ISOs, when they start as usual, do not use that disk.

### Without any disk

`cargo xtask build --livecd` generates `target/windrost-livecd.iso`, meant for a real computer. With it:

- `C:` is in memory, up to 4 GB. **Everything that you do is lost when you turn it off.**
- windrost does not look for the disks of the computer nor write on them, unless you choose in the menu
  [to install it](#installing-it-on-a-disk).
- Of the USB sticks, it only opens the volume `REGISTROS` that the image itself brings, of 64 MB. It
  reads the first sectors of any other one to know that it is not that, and leaves it alone.
- Setting the time does not change the clock of the computer. windrost reads it as universal time, and Windows
  keeps local time there: until you set it, the time is wrong by that difference.
- The touchpad moves the pointer and clicks, if it is of the kind that is connected through I2C to an AMD
  processor, or to one of Intel where that controller is a PCI device. Its speed is in `configuracion ratón`. If it is a precision touchpad, as Windows calls those
  that tell where each finger is:
  - Two fingers scroll up and down, and what is on the screen goes along with them. Sideways, nothing.
  - A short tap is a click, and with two fingers, one of the right button. A tap and then the finger again
    without waiting drags.
  - If the whole touchpad is a button, pressing it with two fingers, or in its bottom right corner, is
    the right one.
  - With a finger resting, another one that comes a moment later clicks with the left button, whether it
    taps or presses, and the first one can drag meanwhile. In the bottom right corner, pressing is still
    the right one.
  - The others work as a plain mouse, with only what they do on their own.
- The sound comes out of the first Intel HD Audio card that has loudspeakers or headphones. The TAS2563
  amplifiers that some laptops have are turned on only while something sounds, and at nearly their lowest
  level: the program with which their maker protects the loudspeakers is not free.

Before the desktop, it shows what it has found in the computer: screen, memory, PCI and USB devices,
Bluetooth, and the wifi card with how many access points it hears. It stays there so that you can take a
photo, until you press Enter or three minutes go by. With Esc the computer turns off instead. No mouse is needed: from the desktop, the Windows key opens the
Start menu, and `poweroff` in the command line turns it off.
If it hangs before that, the last line that starts with `Ahora:` says what it was doing.

Everything that the kernel says, from power-on until you turn it off, is also kept in the volume
`REGISTROS`, in `registro-1.txt`, `registro-2.txt` and so on, one for each time. Unless it has stopped
before finding the stick, you can read it in Windows afterwards. In windrost that volume is usually `D:`,
and you can keep other files there too. Writing the image to the stick again erases it.

Take the stick out only once the computer is off. If you take it out before, windrost says so and goes on,
but that file may be left unfinished.

With a wifi card, that file also says how coming into each network goes, step by step: it helps to find out
why it fails.

Neither the photo nor the file shows names or whole addresses of the devices around.

> [!WARNING]
> It has only been tested in VirtualBox. The ISO of `cargo xtask build` is not for a real computer: it does
> look for disks.

### USB sticks

A USB stick with FAT32, exFAT or NTFS is one more drive, from `D:` onwards. In VirtualBox, give it to the
machine in **Devices > USB**: while windrost has it, Windows does not.

**Before unplugging it, eject it**: right-click the drive and choose **Eject**. It saves what was pending and says
when it can be taken out. If a program has something open in it, it says so and does not eject it.

> [!IMPORTANT]
> Sticks have no journal. Unplugging one without ejecting it, or a power cut, can lose the last changes, and
> one with NTFS can only be read from then on, until it is checked in Windows with `chkdsk /f`.

To **format** it, right-click it and choose **Format…**, or use `format` in the console:

```
format E: /FS:exFAT /V:PHOTOS
```

- The formats are FAT32, exFAT and NTFS. FAT32 is understood by everything, but its files cannot be over 4 GB.
- It always asks before, with the name of the drive and its size. **Everything in it is lost**, and there is
  no switch to skip the question.
- `C:` can be neither formatted nor ejected.
- It refuses a stick with a GPT table or with several partitions that it does not know, because it is
  not clear what would be lost.
- A stick that windrost does not understand also has a letter, so that it can be formatted.

Sticks and disks with **Btrfs** or **ZFS**, which are those of Linux, FreeBSD and many NAS, are drives too, but
windrost only reads them: nothing in them is ever changed, and they can be taken out at any time. The
subvolumes of Btrfs and the datasets of ZFS are folders. What is encrypted, or shared out between several disks, cannot
be opened: see [Compatibility](compatibility.md#usb-and-bluetooth).

> [!WARNING]
> A disk of a NAS that cannot be opened looks like an empty one that asks to be formatted. Formatting it
> erases what it has.

If a drive can only be read, **Properties** says why:

| Reason | What to do |
|---|---|
| It was removed without ejecting it | Check it in Windows, with `chkdsk /f` |
| Windows left changes half done in its log | Plug it in Windows and eject it there |
| There is a hibernated Windows in it | Start that Windows and shut it down completely |
| Something in it is damaged | Copy what you need, and check it in Windows or format it |
| It is write-protected | Move its switch, if it has one |
| It has Btrfs or ZFS | Copy what you need to another drive. To change it, use the system it comes from |

### Power cuts

windrost groups changes and saves them once per second. It writes them to a journal first and then to
their final place. After a power cut, it either completes the recorded changes or leaves things as
they were:

- You can lose the last second of changes, except for what a program saved with `FlushFileBuffers`.
- A file that replaces another, which is how many programs save, is always complete: either the old
  one or the new one.
- If a program modifies a file in place, the result can be a mix of old and new contents. The same
  happens on Windows.

The journal is stored in the gap before the partition, so other systems see a normal NTFS disk. If windrost
is [installed on the disk](#installing-it-on-a-disk), it is at the end of the partition, after the volume.
windrost does not use a journal on disks that it did not prepare.

### Page file

What does not fit in the memory goes to `C:\pagefile.sys`, as on Windows. It is hidden, and no program can open
it. `configuracion sistema` shows how large it is and how much of it is in use, and changes it:

- **Administrado por el sistema**, as it comes: it grows when it is needed.
- **Personalizado**: a size to start with and the one it can reach, from 16 to 4095 MB.
- **Sin archivo de paginación**: the file is deleted, and when the memory runs out, programs fail or close.

It needs [the rights of an administrator](#user-account-control), and is applied on restarting.

## Time zone

windrost starts with the time zone of the Windows computer it was built on.

| Command | What it does |
|---|---|
| `configuracion hora` | Open the [settings window](#settings) to see it or choose another |
| `tzutil /g` | Show the current time zone |
| `tzutil /l argentina` | Search the list; without text, show all of them |
| `tzutil /s Madrid` | Choose one, by a city in its description or by its full name |

Open programs notice the change immediately, except those that use the C library's time functions,
which need to be reopened. Daylight saving time changes automatically, unless you turn it off in
`configuracion hora`.

File times are stored in universal time. If you open the disk from Windows, which expects local time,
they appear shifted by that difference.

### Internet time

windrost keeps the time of the computer's clock, and does not ask the Internet for it unless you choose
it in `configuracion hora`, when it starts or at that moment. In VirtualBox, if the computer sleeps or
the machine is paused, the clock recovers the time it missed a few seconds after coming back, also if
you have chosen another time. From the command line:

| Command | What it does |
|---|---|
| `w32tm /resync` | Set the time now. With `/computer:server`, it asks that server |
| `w32tm /query /status` | Show the server, whether it is asked at startup and the last time it answered |
| `w32tm /config /syncfromflags:manual` | Ask at every startup. With `no`, stop doing it |
| `w32tm /config /manualpeerlist:server` | Choose the server, which is `time.cloudflare.com` at first |

Except for looking at it, they need [the rights of an administrator](#user-account-control): put `sudo` in
front.

## Network

windrost asks the network for its address and its DNS servers. To choose them, open `configuracion ipv4`
or `configuracion ipv6`, or use the command line:

| Command | What it does |
|---|---|
| `ipconfig`, `ipconfig /all` | Show the addresses, and also the DNS servers and the rest |
| `ipconfig /renew`, `ipconfig /release` | Ask for the address again, or give it back |
| `netsh interface ipv4 set address "Ethernet" static 192.168.1.50 255.255.255.0 192.168.1.1` | Choose the address, the mask and the gateway |
| `netsh interface ipv4 set address "Ethernet" dhcp` | Ask the network for it |
| `netsh interface ipv4 set dnsservers "Ethernet" static 1.1.1.1` | Choose the DNS server. `add dnsservers` adds the second one |
| `netsh interface set interface "Ethernet" disabled` | Turn the card off. With `enabled`, turn it on |
| `netsh interface set interface "Ethernet" newname=Casa` | Change its name |
| `netsh interface set interface "Ethernet" category=private` | Say that the network is one you trust, and not a public one, which is what a new one is: the [firewall](#firewall) then uses the rules of the private ones, and confined programs that ask for the local network can use it. With `public`, back to that. Each network keeps its own, even if the card goes into another one in between. `netsh interface show category` shows it. It is specific to windrost |

Changing it needs [the rights of an administrator](#user-account-control): put `sudo` in front of the command.
What you choose is kept between restarts. Each card has one chosen address of each version and two DNS
servers.

The proxy is used by the programs that ask Windows for it, as in Windows. windrost does not detect it by
itself and does not run configuration scripts (`.pac`).

### Firewall

Nothing on the network can reach the programs of windrost unless a rule allows it. What the programs ask for
does come back, and they can connect to each other inside the computer. The only rules at the start answer
`ping`, and only to the computers on the same network.

`firewall`, also in Start, shows and changes it. It is in Spanish and in English, depending on the
[languages you have chosen](#language-of-the-programs); here are its Spanish names:

- **Firewall de este equipo:** turns it on and off, and chooses what is done with what no rule mentions. There
  is one of each for the private networks, for the public ones and for those of a domain, where windrost never
  is. It says which one is in use.
- **Reglas de entrada** and **Reglas de salida:** what can come in and go out. Each rule allows or blocks, and
  can be for one program, protocol, ports, addresses and kinds of network. If one allows something and another blocks it, the
  one that blocks wins.
- **Conexiones:** which programs are connected or waiting. A rule can be made from any of them.
- **Bloqueos:** what has not been let through since the computer started. To let a program receive
  connections, open it, connect from the other computer, select it here and choose **Permitir…**

The actions are on the right, in the menus and with the right button. `Ctrl+1` to `Ctrl+5` change what is
shown, `Ctrl+N` makes a rule, `Ctrl+H` enables or disables it, and `Supr` deletes it.

Changes take effect at once, also for the connections that are already open and when going into a network of
another kind, and are kept after restarting.
They need [the rights of an administrator](#user-account-control): the window offers to open again with them,
and the commands need `sudo` in front.

| Command | What it does |
|---|---|
| `netsh advfirewall show allprofiles` | Whether it is on, and what it does without a rule, in each kind of network. There are also `currentprofile`, `privateprofile`, `publicprofile` and `domainprofile`, here and in the next one |
| `netsh advfirewall set allprofiles state off` | Turn it off. With `on`, turn it on |
| `netsh advfirewall show blocked` | What it has blocked. It is specific to windrost |
| `netsh advfirewall firewall show rule name=all` | The rules |
| `netsh advfirewall firewall add rule name="Web" dir=in action=allow protocol=tcp localport=80,443` | Add one. It also takes `profile=private,public`, `program`, `remoteip`, `remoteport` and `enable` |
| `netsh advfirewall firewall set rule name="Web" new enable=no` | Change it |
| `netsh advfirewall firewall delete rule name="Web"` | Delete it |
| `netsh advfirewall reset` | Go back to the rules at the start |

#### The same program on Windows

`firewall.exe` can be copied to Windows 11, where it shows and changes the firewall of Windows. There:

- What a rule asks for that cannot be changed here, such as a service, is shown in **Además** and kept.
- Looking at the rules is allowed to anyone. Changing them, and seeing **Bloqueos**, needs an administrator:
  the program offers to open again as one.
- Rules made by others are not seen until **Actualizar** (`F5`).
- **Restaurar** also deletes the rules that other programs have added. Save a copy before with
  `netsh advfirewall export file.wfw`.

It has only been tested with a simulated Windows firewall, not on a real Windows.

## Copying files over SSH

`scp` is included. `ssh` is installed with `gestor install puressh`.

```
ssh user@host                              the first time, to accept the server
scp C:\file.txt user@host:/path/           upload
scp user@host:/path/file.txt C:\copy       download
```

`scp` needs a private key without a passphrase in `C:\Users\usuario\.ssh\id_ed25519`, created on
another system. It does not support passwords. Check the server's fingerprint before accepting it: if
`scp` does not know the server, or its key has changed, it refuses to connect.

## Shutting down and restarting

Use the power button in the Start menu, or a command:

| Command | What it does |
|---|---|
| `shutdown /s`, `halt`, `poweroff` | Shut down |
| `shutdown /r`, `reboot` | Restart |
| `shutdown /l` | Sign out |
| `shutdown /s /t 60` | Shut down in 60 seconds, with a notice |
| `shutdown /a` | Cancel a shutdown that is waiting |

Open programs are asked first, as in Windows: one with unsaved work can offer to save it, or refuse, and
then nothing is turned off. Those that do not answer are not waited for. With `/f`, or with `/t` and some
seconds, they are told but cannot refuse. At the end, windrost finishes pending writes.

The power button of the computer does the same as `shutdown /s`. If a program does not let windrost turn
off, press it again after five seconds: that time nobody can refuse.

## In VirtualBox

There are no guest additions to install: windrost already includes this.

- **Mouse**: it goes in and out of the window by itself. For a game that needs to capture it, turn off
  Input > Mouse Integration, and press the right Ctrl key to release it.
- **Screen**: it takes the size of the window, also in full screen (right Ctrl + F), up to 3840 × 2160.
  The one chosen in `configuracion pantalla` comes back when windrost restarts, until the size of the window
  changes.
- **Clipboard**: text and images are copied and pasted in both directions, up to 40 MB. Anything that you
  copy in Windows can then be read by the programs of windrost: to avoid it, choose Devices > Shared
  Clipboard > Disabled. Files are not shared.
- **Shared folders**: each folder that you add in Devices > Shared Folders is a drive, with the letter
  that you write in **Mount point**, such as `E:`, or from `Z:` backwards. You can add and remove them
  with the machine on. The programs of windrost can change and delete what is there, unless you mark it as
  read-only.
- **Saving the state**: File > Close > Save the machine state keeps everything as it is, and the clock is
  set when it comes back. Connections with other computers may have been closed meanwhile.
- **Shutting down**: File > Close > Send the shutdown signal is the power button.

`cargo xtask run` leaves all of it ready, except the folders, which you choose. In a machine of your own,
make the disk with [`cargo xtask disk`](#other-disks), turn on the shared clipboard and give it 128 MB of
video memory for large windows. These work:

| Part | Which ones |
|---|---|
| Disk | IDE, SATA (AHCI), NVMe and VirtIO (`virtio-scsi`) |
| Graphics | `VBoxVGA`, `VBoxSVGA` and `VMSVGA`, without 3D acceleration |
| Network | Intel PRO/1000, PCnet and VirtIO (`virtio-net`) |
| Sound | Intel HD Audio and ICH AC97 |
| USB | The 3.0 controller (xHCI) |
