# Compatibility

What mi-os supports and what it lacks. The libraries implement what the tested programs need, not
everything in Windows. When a feature is missing, they return the error that a Windows system without
that feature would return, so that programs can continue without it.

- [Libraries](#libraries)
- [Library details](#library-details)
- [3D graphics](#3d-graphics)
- [Fonts and icons](#fonts-and-icons)
- [Notes on specific applications](#notes-on-specific-applications)
- [System limitations](#system-limitations)

## Libraries

| Area | Libraries |
|---|---|
| System | `ntdll`, `kernel32`, `advapi32`, `version`, `dbghelp` |
| C runtime | `msvcrt`, `ucrtbase`, `VCRUNTIME140` |
| Windows and drawing | `user32`, `gdi32`, `gdiplus`, `msimg32`, `dwrite`, `uxtheme`, `dwmapi`, `imm32` |
| Controls and dialogs | `comctl32`, `comdlg32`, `msftedit` |
| Shell and COM | `shell32`, `shlwapi`, `combase`, `ole32`, `oleaut32`, `propsys` |
| Network and security | `ws2_32`, `iphlpapi`, `wininet`, `secur32`, `crypt32`, `bcrypt`, `wintrust` |
| 3D graphics | `d3d8`, `d3d9`, `d3d10core`, `d3d11`, `dxgi`, `vulkan-1`, `opengl32` |
| Multimedia | `winmm` |

Some of them are provided by another library. For example, `advapi32` is part of `kernel32`, and
`ole32` is part of `combase`.

## Library details

### System

**`advapi32`**
- There is no credential store (`CredWriteW` fails), no services and no event log. ETW events are
  accepted, but nothing listens to them.
- Access control lists can be created and read, but mi-os does not enforce them.
- The old cryptography functions (`Crypt*`) provide hashes and random numbers, but no keys.
- Loading or saving part of the registry as a file (`RegLoadKeyW`, `RegSaveKeyW`) and
  `InitiateShutdownW` fail with a missing-privilege error.
- `CreateRestrictedToken` **always fails**. mi-os cannot confine a program, and claiming otherwise
  would be misleading.

**`kernel32`**
- Job objects can be created, but their limits are not applied.
- There are no pseudoconsoles (`CreatePseudoConsole`).
- Global atoms are only visible to the program that creates them, and there is no DDE.
- `SetWaitableTimer` can be used for waiting, but does not call a function in the program. Thread
  pool timers do.
- `GetLogicalProcessorInformationEx` is not supported. `GetLogicalProcessorInformation` is.

**`dbghelp`**
- Walks the stack, but only knows the names of functions exported by each DLL. It does not read
  symbol files.
- Memory dumps (`MiniDumpWriteDump`) contain threads, modules, the exception and, if requested, all
  the memory and its map.

### Windows and drawing

**`user32`**
- Provides window classes, messages, frames, menus, dialogs and the basic controls.
- Windows can have any shape (`SetWindowRgn`), without smoothed edges, or use per-pixel transparency
  (`UpdateLayeredWindow`).
- Global hotkeys (`RegisterHotKey`) are not supported. The only system-wide hooks are the low-level
  keyboard and mouse ones.
- A program's own mouse pointers are shown as the standard arrow.
- `Edit` only undoes the last change, does not support right-to-left text and does not expose its
  memory (`EM_GETHANDLE`). Lists cannot be filled with the files in a folder (`DlgDirList`).
- If a program stops responding, its window cannot be moved.

**`gdiplus`**
- Draws shapes, text and images. Opens PNG, JPEG, GIF, BMP and TIFF, and saves PNG and BMP. It does
  not open icons or metafiles.

**`dwrite`**
- Measures, lays out and draws text with the same metrics as Windows for the same fonts. It lacks
  color fonts, ligatures, right-to-left text, underlining and automatic line wrapping.

**`d2d1`**
- Only the matrix and color calculations are present. Creating a Direct2D factory fails, so programs
  must draw another way.

**`dwmapi`, `uxtheme` and `imm32`**
- There is no desktop composition, so there are no transparent frames or dark title bars.
- There are no visual styles, and programs draw in the classic way.
- There is no input method editor for Chinese, Japanese or Korean.

### Controls and dialogs

**`comctl32`**
- Provides lists, trees, tabs, toolbars, status bars, progress bars, rebars, sliders, up-down
  controls, tooltips, links, image lists, calendars, date pickers, IP addresses, hot keys, extended
  combo boxes, pagers, property sheets and wizards.
- Uses version 6 behavior even if the program has no manifest, with a flat Windows 10 look.
- Lists have no groups, tabs cannot be vertical, and toolbars cannot be customized by the user.
- Task dialogs always show their details and have no progress bar.

**`comdlg32`**
- Provides the open, save, folder, color, font, find and replace dialogs, both in the classic form and
  through `IFileDialog`. Programs can add controls to the open and save dialogs.
- `IFileDialog` lacks file properties, program-defined filters (`SetFilter`) and `IFileDialog2`. The
  color, font and find dialogs do not accept program templates.
- Printing dialogs report that there are no printers.

**`msftedit`**
- The rich text control (`RICHEDIT50W`) supports fonts, colors, paragraphs, lists, tabs, links,
  multi-level undo, zoom, search and RTF.
- It does not store images or objects, and tables become tab-separated text.
- It lacks the text object model (`ITextDocument`), the windowless control and dragging text. The old
  classes in `riched20.dll` are not available.

### Shell and COM

**`shell32`**
- Copies, moves, renames and deletes with `SHFileOperationW` and `IFileOperation`. **There is no
  Recycle Bin**: files are deleted permanently even if the program asks to be able to undo it.
- Creates and reads shortcuts (`IShellLinkW`), compatible with Windows in both directions. If the
  target of a shortcut moves, mi-os does not search for it.
- `ShellExecute` opens programs, scripts, shortcuts and documents with the program registered in
  `HKEY_CLASSES_ROOT`. For unknown types, it asks which program to use. It does not open folders or
  Internet addresses.
- `IShellFolder` is basic: it can open folders, but not list their contents.
- There is no notification area (`Shell_NotifyIconW` fails) and there are no shell change
  notifications (`SHChangeNotifyRegister`).

**`combase` and `ole32`**
- COM objects can be created from mi-os libraries and from classes that the program registers itself.
  They can be used from other threads of the same program, but not from other programs.
- The clipboard works. Drag and drop only works between windows of the same thread.
- Memory streams, monikers and `HSTRING` are supported. WinRT classes, compound documents
  (`StgOpenStorage`) and embedding objects from other programs are not.

**`oleaut32` and `propsys`**
- Support `VARIANT`, `SAFEARRAY`, dates, `PROPVARIANT`, conversions and arithmetic. Numbers and dates
  always use US formats.
- There are no type libraries (`LoadTypeLib` fails) and no property descriptions.

### Network and security

**`ws2_32`**
- IPv4 with outgoing connections only: `listen` and `accept` fail. There are no raw sockets and no
  overlapped Winsock operations. IPv6 addresses can be read and written, but not used.
- To wait for several sockets, use `select`, `WSAEventSelect` or `WSAAsyncSelect`. Programs based on
  `tokio` work.

**`crypt32`, `bcrypt` and `wintrust`**
- Server certificates are validated against Mozilla's root certificates: signature, dates, usage and
  name. Revocation is not checked, and programs that ask are told so.
- The `ROOT` store cannot be opened, and there is nowhere to keep private keys, so `.pfx` files cannot
  be imported.
- `CryptProtectData` uses a key stored in the user's folder. It protects an encrypted file that is
  copied elsewhere, but not from other programs on mi-os.
- `bcrypt` provides hashes, AES, RSA and elliptic curves.
- `WinVerifyTrust` distinguishes unsigned, modified and intact programs, but **never reports a
  signature as trusted**, because mi-os does not have the root certificates used for signing software.

**`secur32`**
- TLS through Schannel. Kerberos and NTLM are not available.

**`wininet`**
- HTTP and HTTPS downloads, without a cache, saved cookies or FTP.

### Multimedia and printing

- `winmm` provides timers, with a resolution of 10 milliseconds. There is no sound or video.
- There are no printers: lists are empty and `StartDoc` always fails.

## 3D graphics

mi-os does not use the graphics card. The processor draws everything:

| API | Implementation |
|---|---|
| Direct3D 8, 9, 10 and 11 | [DXVK](https://github.com/doitsujin/dxvk), which translates it to Vulkan |
| Vulkan 1.4 | lavapipe, from Mesa, through mi-os's own `vulkan-1.dll` |
| OpenGL 4.6 | llvmpipe, from Mesa |

There is a test program for each one, which draws a rotating triangle:

```powershell
cargo xtask build
cargo xtask run target\x86_64-pc-windows-gnu\usuario\direct3d.exe
cargo xtask run target\x86_64-pc-windows-gnu\usuario\vulkan.exe
cargo xtask run target\x86_64-pc-windows-gnu\usuario\opengl.exe
```

- Direct3D 12, `d3d10.dll` and `d3dcompiler_47.dll` are missing. A program that compiles its shaders
  at startup must include the compiler. Direct3D 8 and 10 have not been tested.
- Libraries placed next to a program, or installed with `gestor`, take priority over the included ones.
- mi-os sets `GALLIVM_PERF=nopt`, which halves shader compilation time so that programs open sooner.
  In exchange, drawing was 6 to 10% slower in the triangle tests. To favor drawing speed, run
  `set GALLIVM_PERF=` in the console before starting the program.
- For DXVK messages, set `DXVK_LOG_LEVEL=info`. They are written to a file in the current folder.
- The Mesa binaries come from [build-mesa](https://github.com/mmozeiko/build-mesa), which builds them
  on GitHub.

## Fonts and icons

- Windows use Selawik, with the metrics of Segoe UI. The console and fixed-width text use Cousine, with
  the metrics of Courier New. Symbols that they lack come from Noto Sans Symbols. There are no color
  emoji.
- Italics are drawn by slanting the regular font.
- Programs that use "Segoe Fluent Icons" or "Segoe MDL2 Assets" get equivalents from
  [Fluent UI System Icons](https://github.com/microsoft/fluentui-system-icons). Only the icons listed in
  `usuario/gestor/iconos.txt` are included, and `dwrite` does not use this font.

## Notes on specific applications

The [README](../README.md#application-compatibility) has the summary of results.

- **arke:** creates, copies, renames, deletes and opens files, and lets you choose the program to open
  them with. It uses about 110 MB of memory.
- **SumatraPDF:** opens PDF files, changes pages, searches and shows its menus. It cannot print. Other
  formats have not been tested.
- **PhotoCraft:** can be installed from Rustyard as an `.msi` and takes up about half a gigabyte. When
  it warns "Switched to CPU rendering", close the message with Escape. If you choose "Keep Using CPU",
  it will no longer open, because that mode needs Direct3D 12. To fix it, delete
  `AppData\Roaming\Photocraft`.
- **skim:** needs a list from another command, so use it from a shell such as `brush`: `ls | sk`.
- **just:** add `set shell := ["brush", "-c"]` to your `justfile`, because mi-os does not include `sh`.
- **procs and bottom:** show processes and usage, but not which program owns each network connection,
  temperatures or the activity of each disk.

## System limitations

**Processors and scheduling**
- Up to 64 processors, in a single group. All threads share one table and one lock, which would slow
  down machines with many more processors than the usual four.
- The first processor handles all device interrupts.
- There is no priority inheritance for mutexes. Instead, a thread that has waited one second runs
  briefly ahead of the others. The real-time class is limited to high priority.

**Memory**
- Memory is only used when it is touched, and programs share the pages they read from executables.
  There is no page file: when memory runs out, requests fail.
- mi-os keeps using Limine's page tables and does not reclaim their memory.

**Disk and files**
- The disk handles one request at a time, with DMA when available.
- Symbolic links can point to files but not folders, and there are no hard links. Other systems see
  the links as ordinary files, because FAT does not support them.
- Named pipes only connect programs on the same computer, cannot be listed, and do not support
  impersonation.

**Network**
- Only the Intel e1000 network card is supported. It is checked one hundred times per second, without
  interrupts.

**Security**
- There are no user permissions. Running as administrator is the same as running normally.

**Consoles**
- Console windows have no menu of their own and a fixed font size.
