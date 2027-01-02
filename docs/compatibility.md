# Compatibility

What windrost supports and what it lacks. The libraries implement what the tested programs need, not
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
| System | `ntdll`, `kernel32`, `kernelbase`, `advapi32`, `msi`, `rpcrt4`, `version`, `dbghelp`, `imagehlp`, `normaliz`, `authz`, `avrt`, `hid`, `winusb` |
| C and C++ runtime | `msvcrt`, `ucrtbase`, `VCRUNTIME140`, `VCRUNTIME140_1`, `MSVCP140`, `MSVCP140_1`, `MSVCP140_2`, `MSVCP140_ATOMIC_WAIT`, `MSVCP140_CODECVT_IDS` |
| Windows and drawing | `user32`, `gdi32`, `gdiplus`, `msimg32`, `d2d1`, `d3dcompiler_47`, `dwrite`, `usp10`, `uxtheme`, `dwmapi`, `imm32`, `oleacc` |
| Controls and dialogs | `comctl32`, `comdlg32`, `msftedit` |
| Shell and COM | `shell32`, `shlwapi`, `shcore`, `combase`, `ole32`, `oleaut32`, `propsys`, `oledlg`, `taskschd` |
| Network and security | `ws2_32`, `wsock32`, `dnsapi`, `mpr`, `iphlpapi`, `dhcpcsvc`, `wininet`, `winhttp`, `wldap32`, `secur32`, `crypt32`, `bcrypt`, `ncrypt`, `cryptui`, `credui`, `cryptsp`, `wintrust` |
| 3D graphics | `d3d8`, `d3d9`, `d3d10core`, `d3d11`, `d3d12`, `dxgi`, `vulkan-1`, `opengl32` |
| Multimedia | `winmm`, `mmdevapi`, `dsound`, `xaudio2_9`, `mf`, `mfplat`, `mfplay`, `mfreadwrite`, `evr`, `dxva2`, `msacm32` |

Some of them are provided by another library. For example, `advapi32` is part of `kernel32`, and
`ole32` is part of `combase`.

Some are there only so that the programs that ask for them can start. They have no device or service
behind them, and say so with the error that Windows gives in that case:

- Devices: `hid`, `winusb`, `winscard` (smart cards), `winbio` (fingerprints), `tbs` (security chip)
  and `dinput8`.
- Sound, video and graphics: `windowscodecs`, `dcomp`, `dxva2`, `msacm32`, `msvfw32`, `avifil32` and `avicap32`
  (cameras).
- Network: `wldap32`, `httpapi`, `fwpuclnt`, `ndfapi`, `nci` and `traffic` (priority of some connections).
- Services: `cldapi` (files in the cloud), `rstrtmgr`, `dbgeng` and `sas`.
- Windows that windrost does not draw yet: `credui` (asking for a password), `cryptui` (certificates)
  and `oledlg` (inserting objects).

## Library details

### System

**`advapi32`**
- There is no credential store (`CredWriteW` fails). ETW traces work between programs, with
  [limits](ntdll.md#traces). The [event log](#system-limitations) is there, with its functions of before and since Windows Vista.
- Services and permissions work, with the limits in [System limitations](#system-limitations).
- `NotifyServiceStatusChange` fails, and so do the functions for whole trees
  (`TreeSetNamedSecurityInfo`).
- Privileges are those that Windows gives to each integrity level, and can be turned on, off and
  removed. Many operations do not ask for theirs yet.
- The old cryptography functions (`Crypt*`) provide hashes and random numbers, but no keys.
- Transactions (`ktmw32` and `RegCreateKeyTransactedW`) work in the registry, but not in files: `CreateFileTransactedW`
  and the like are not supported. See [`ntdll`](ntdll.md#transactions).
- Parts of the registry are saved, restored and loaded as files in the format of Windows
  (`RegSaveKeyW`, `RegRestoreKeyW`, `RegLoadKeyW`). A file that Windows left half written, whose last
  changes are in its `.LOG1` and `.LOG2`, is rejected.
- `InitiateShutdownW` fails with a missing-privilege error.
- `CreateRestrictedToken` only accepts `LUA_TOKEN`, which gives a medium integrity token, and
  `DISABLE_MAX_PRIVILEGE`, which takes the privileges away. It fails when asked to disable or restrict
  identifiers: windrost cannot enforce that, and claiming otherwise would be misleading. For the same
  reason, `SetTokenInformation` only accepts default permissions that let the user do everything.

**`kernelbase`**
- Has `WaitOnAddress` and the functions that wake it, which on Windows are not in `kernel32`: some programs look for them
  there to find out which Windows it is. Everything else that is asked of it is that of `kernel32`.

**`msi`**
- It has the 264 functions that Microsoft documents (`MsiOpenDatabase`, `MsiInstallProduct`, `MsiApplyPatch`…), each
  with its texts in both forms and with its number. `msiexec` is only a small program that uses it.
- Packages can be created and changed with SQL, compared, joined, exported and turned into patches. What
  the functions say of a product is in the registry, where Windows has it.
- It runs the 64-bit DLLs of the packages, which get the installation and can use these functions. They
  run inside the same program: one that fails badly closes the installer.
- Patches have to bring whole files. Those with only the differences give error 1637, and those for an
  administrative image too.
- Installing something only when it is first used is not supported: the functions for that
  (`MsiAdvertiseProduct`, `MsiAdvertiseScript`, `MsiProcessAdvertiseScript`) give error 120.
- `MsiEndTransaction` can undo what was installed, but not what was updated or removed. Another process
  cannot join a transaction.
- The undocumented functions, such as `MsiDecomposeDescriptor`, are not there.

**`ntdll`**
- It exports all the functions in Wine's list that exist in 64-bit Windows, so that programs can start, but
  some do no real work: [`ntdll` functions that do no real work](ntdll.md) lists them.
- The page at `0x7FFE0000` (`KUSER_SHARED_DATA`) gives the time and the version, but not the time zone or the
  features of the processor. Programs made with Go need it.
- `NtAssociateWaitCompletionPacket` does not accept mutexes or completion ports.

**`kernel32`**
- Job objects group processes, limit their memory, processor time and number, and end them together.
- Memory can be shared between programs, by name or through a file (`CreateFileMapping`).
- Pseudoconsoles (`CreatePseudoConsole`) are supported.
- Text is converted from and to 38 code pages. The tables of all but the usual ones are in
  `codepages.dll`, which is specific to windrost.
  54936 and 51932 follow the current standards, which differ from Windows in a few characters.
- Global atoms are shared by all programs, but they only last while a program that uses them is open. There is
  no DDE.
- Programs can use the AVX and AVX2 instructions if the processor has them. Exceptions and
  `GetThreadContext` give their registers (`LocateXStateFeature`). AVX-512 is not available, and
  `SetThreadContext` fails.
- Texts and other resources are given in the languages the user prefers, also those in `.mui` files. Listing
  the resources of a program does not include those of its `.mui` files.
- Timers (`SetWaitableTimer`) can also call a function in the program. Their resolution is 10
  milliseconds.

**`dbghelp`**
- Walks the stack, but only knows the names of functions exported by each DLL. It does not read
  symbol files.
- Memory dumps (`MiniDumpWriteDump`) contain threads, modules, the exception and, if requested, all
  the memory and its map.

**`imagehlp`**
- Reads the signatures of a program and calculates its checksum, but does not add or remove
  signatures. The rest is that of `dbghelp`.

**`avrt`**
- Gives more priority to the threads that ask for it, but does not reserve processor time for them.

**`authz`**
- It says what an account, or whoever a token is of, can do with something, from its owner and its list. It does not
  look at the integrity level of the object, nor call the functions that the program gives it, and it does not list
  the groups of the account.

**`rpcrt4`**
- Creates and converts identifiers (`UuidCreate`) and the texts of the addresses
  (`RpcStringBindingCompose`).
- There are no calls between programs or computers: they raise "the server is unavailable".

### C and C++ runtime

- `MSVCP140.dll` has the 1515 functions and objects of the one for Visual Studio 2015 to 2026: streams,
  locales, threads, clocks, files and exceptions. It is compared with the Windows one.
- The only locale is "C", with its texts in UTF-8 if the program asks for `.utf8`. `std::locale("es-ES")`
  throws an exception, as with a locale that Windows does not have.
- `<chrono>` has no time zones, because there is no `icu.dll`. The functions return an error.

### Windows and drawing

**`usp10`**
- Orders texts that mix both directions, and measures, draws, breaks and justifies them.
- Each character is one glyph: Arabic letters are not joined, and the syllables of the scripts of
  India are not composed. `dwrite` does both.

**`oleacc`**
- Describes each window as a whole: its name, role, state, place and children. The items inside a
  control, such as the rows of a list, are not described one by one.

**`user32`**
- Provides window classes, messages, frames, menus, dialogs and the basic controls.
- Windows can have any shape (`SetWindowRgn`), without smoothed edges, or use per-pixel transparency
  (`UpdateLayeredWindow`).
- Programs can register global hotkeys (`RegisterHotKey`) and use their own mouse pointers, including
  animated ones. The only system-wide hooks are the low-level keyboard and mouse ones.
- `Edit` only undoes the last change and does not support right-to-left text.
- Keyboard layouts are those of Windows, with their accents (`ToUnicodeEx`, `LoadKeyboardLayout`). The
  layout in use is the same for all programs, and there are no input methods.
- `SystemParametersInfo` changes the background of the desktop (`SPI_SETDESKWALLPAPER`) and loads the
  pointers of the registry again (`SPI_SETCURSORS`). `SetSystemCursor` changes one of them.
- `SystemParametersInfo` changes the repetition of the keyboard, the sticky keys, the filter keys and
  the toggle keys, and the speed, the buttons, the wheel and the double click of the mouse. The other
  accessibility options are not available.
- Messages with texts between programs carry only those of `WM_GETTEXT`, `WM_SETTEXT` and
  `WM_COPYDATA`, not those of the lists.
- If a program stops responding, its window cannot be moved.

**`gdiplus`**
- Has every documented function: shapes, gradients, textures, hatches, pens with caps and dashes, regions, text,
  images with color changes, and effects. For the same drawing the pixels are those of Windows, except a few on the
  edge of curves and thick lines.
- Opens PNG, JPEG, GIF, BMP, TIFF, icons and metafiles (WMF, EMF and EMF+), and saves PNG, JPEG, GIF, BMP
  and TIFF, with several pages in the last one.
- Records and plays metafiles. When converting one of GDI to GDI+, the GDI records are kept inside instead of
  being translated: it looks the same, but a program that goes through the steps finds others.
- Works with 8 bits per color: there are no formats of 48 or 64 bits, nor 16-bit grays. JPEG and TIFF files
  with CMYK colors open as RGB. Blur, red-eye and optimal palettes give similar colors, not the same ones.

**`dwrite`**
- Measures, lays out and draws text with the same metrics as Windows for the same fonts. Edges differ
  slightly.
- Supports ligatures, right-to-left and vertical text, underlining, strikethrough and line wrapping.
- Opens WOFF and WOFF2 files, downloads fonts through the program's own loaders, and draws color fonts
  made of layers or PNG images. Gradient color fonts (`COLR` version 1) and fonts with JPEG or TIFF
  images are not supported.

**`d2d1`**
- Draws shapes, brushes, layers, images and text in a window, a GDI context, memory or a Direct3D
  surface. The processor does the drawing.
- Includes device contexts (`ID2D1DeviceContext`), command lists and effects. Some photo effects do not
  produce the same colors as Windows. Colors are stored with 8 bits.
- Draws SVG documents (`ID2D1SvgDocument`), with the same elements and attributes as Windows: no text,
  filters, masks or style sheets. Programs can read and change them.
- Draws ink, gradient meshes, GDI metafiles, compressed images (BC1 to BC3) and image sources.
- Effects with the program's own shaders, printing and image sources in video formats are not
  supported, and requesting them fails.

**`dwmapi`, `uxtheme` and `imm32`**
- The desktop is always composed, and by the kernel: there is no `dwm.exe`, nor does it use the graphics
  card.
- `DwmExtendFrameIntoClientArea` puts the frame behind the client area and `DwmEnableBlurBehindWindow` lets
  what is below be seen, with the opacity of each pixel. Nothing is blurred, and there is no acrylic or
  mica: requesting them fails.
- `DwmFlush` and `DwmGetCompositionTimingInfo` follow a clock of 60 renewals per second, not the ones of the
  screen.
- Windows can be cloaked (`DWMWA_CLOAK`), and thumbnails show another window live.
- `DwmSetWindowAttribute` gives a window the dark title bar and its own colors for the title, its text and
  the border.
- There is no DirectComposition (`dcomp`).
- There are no visual styles, and programs draw in the classic way.
- `DwmGetColorizationColor` and `GetSysColor` say the accent that has been chosen, and
  `AppsUseLightTheme` whether programs should be dark. The changes are told with `WM_SETTINGCHANGE` and
  `ImmersiveColorSet`.
- There is no input method editor for Chinese, Japanese or Korean.

### Screen

- `ChangeDisplaySettings` and its variants change the resolution and the orientation, between 640 × 480
  and 3840 × 2160 depending on the memory of the card. It works with the cards that share the interface
  of Bochs: those of VirtualBox (`VBoxVGA`, `VBoxSVGA` and `VMSVGA`, without 3D) and QEMU. On any other one, the mode set at boot is the only
  one. A game that changes it with `CDS_FULLSCREEN` and closes without putting it back leaves no trace.
- In VirtualBox, the screen takes the size of the window, with the width in steps of eight pixels. It is
  not saved, and choosing a mode in the settings window takes its place.
- There is only one screen, always at 60 Hz, 32 bits per pixel and a scale of 100 %.
- `SetDeviceGammaRamp` changes the colors that are seen, together with the brightness, the night light and
  the tint of the settings window. The brightness darkens the picture, not the lamp of the screen, and
  screenshots taken outside windrost show it. There are no color profiles or HDR.
- Programs can copy what is on the screen with `BitBlt`, `StretchBlt` or `GetPixel`, without the pointer. Nothing
  can be drawn on the screen itself, outside a window. While windrost asks for the rights of an
  administrator, copying it fails.
- The mode, the brightness, the night light and the tint are still there after a restart. The hours of
  the night light are followed by the taskbar: without the desktop, it does not change by itself.

### Controls and dialogs

**`comctl32`**
- Provides lists, trees, tabs, toolbars, status bars, progress bars, rebars, sliders, up-down
  controls, tooltips, links, image lists, calendars, date pickers, IP addresses, hot keys, extended
  combo boxes, pagers, property sheets and wizards.
- Uses version 6 behavior even if the program has no manifest, with a flat Windows 10 look.
- Lists can have groups, tabs can be vertical, and users can customize toolbars. Groups
  can have descriptions and show only their first rows.
- Provides task dialogs (`TaskDialogIndirect`).
- Animations must be silent AVI files, uncompressed or in `BI_RLE8`. Calendars are Gregorian only.

**`comdlg32`**
- Provides the open, save, folder, color, font, find and replace dialogs, both in the classic form and
  through `IFileDialog`. Programs can add controls to the open and save dialogs.
- `IFileDialog` and `IFileDialog2` lack file properties. The color, font and find dialogs accept
  program templates.
- `SHBrowseForFolderW` opens the same dialog used to choose folders. The program's callback function can set
  the first folder and the text of the button, and refuse the chosen one. It is told which folder is chosen only
  when the button is pressed, and a folder outside the root opens the dialog again.
- The print and page setup dialogs work with the PDF printer. The property sheet version
  (`PrintDlgExW`) shows the same dialog, without the program's own pages.

**`msftedit`**
- The rich text control (`RICHEDIT50W`) supports fonts, colors, paragraphs, lists, tabs, links,
  multi-level undo, zoom, search and RTF.
- It does not store images or objects, and tables become tab-separated text.
- It provides the text object model (`ITextDocument2`) and the windowless control
  (`CreateTextServices`), without formulas, drop caps or multiple selections.
- Selected text can be dragged inside the control and to other programs. The old classes in `riched20.dll` are not available.

### Shell and COM

**`shell32`**
- Copies, moves, renames and deletes with `SHFileOperationW` and `IFileOperation`. If the program asks
  to be able to undo it, deleted files go to the Recycle Bin, which stores them like the Windows one.
  They can be restored from there.
- Creates, reads and changes shortcuts (`IShellLink`), compatible with Windows in both directions. If the
  target of a shortcut moves, windrost does not search for it.
- `ShellExecute` opens programs, scripts, shortcuts and documents with the program registered in
  `HKEY_CLASSES_ROOT`. For unknown types, it asks which program to use. Folders open in `explorer`, unless
  another file manager is registered. Video and sound files open in PlayForge or, without it, `.wav`
  ones in `player`. Addresses open in the program registered for their protocol. For `http`, `https`
  and web pages, if there is none, that is [Sanderling](user-guide.md#web-browser), if it is installed.
- `IShellFolder` lists, names, opens and renames the contents of folders. Its view (`IShellView`,
  `IFolderView2`) sorts and groups by any column, and programs can place it in their own windows with
  `ExplorerBrowser`. The columns are name, size, type and date.
- Item properties (`IPropertyStore`) are limited to those columns, program versions and little else.
- `SHObjectProperties` shows the properties of a file, folder or disk. The drives with permissions have the page
  "Seguridad" and "Acceso efectivo". The audit is in a button of the dialog of the permissions, for one thing at a
  time. It always opens on the first page. After them come the pages
  that other programs add (`IShellPropSheetExt`), for a type of file, for any file, for folders and for drives. Each
  program receives the files as a list of paths (`CF_HDROP`), and not as `Shell IDList Array`. `SHOpenPropSheet` and
  `SHCreatePropSheetExtArray` open them for the programs too. The other extensions of the desktop, such as menus,
  icons and columns, are not loaded.
- `aclui.dll` shows and changes the permissions of what each program keeps (`ISecurityInformation`): `EditSecurity`,
  `CreateSecurityPage` and `EditSecurityAdvanced`. What is accepted in the dialog is given to the program at once, and
  not when the sheet is accepted. It has the audit (`SI_EDIT_AUDITS`), but no
  effective access, and those that need their own
  interfaces (`ISecurityInformation2` and later) are not used.
- `SHMultiFileProperties` shows those of several at once. They are changed only in the ones that were chosen, not in
  what is inside the folders, and there is no effective access.
- Change notifications (`SHChangeNotifyRegister`) report changes made on the disk by any program. What a
  program announces with `SHChangeNotify` only reaches its own windows.
- The notification area belongs to the desktop: without it, `Shell_NotifyIconW` fails, as in Windows
  without a taskbar.

**`combase` and `ole32`**
- COM objects can be created from windrost libraries, from classes that the program registers itself and from the
  DLLs that programs install (`InprocServer32`), by their number or by their name (`ProgID`). As on Windows, a
  program with the rights of an administrator only uses those installed for the whole computer.
- They can be used from other threads of the same program, but not from other programs, so the classes that are
  programs of their own (`LocalServer32`) are not opened. An object that asks for a single thread
  (`ThreadingModel=Apartment`) is given as it is to whoever creates it from another kind of thread.
- The clipboard works, and in VirtualBox its text and images are shared with the computer. Drag and drop works between windows of any program, with text, rich text, files and any other data given in memory or as an `IStream`; images given as a `HBITMAP` or a metafile are not carried to another program. What is dragged has no picture: only the pointer changes. Unlike in Windows, plain text boxes (`EDIT`, such as that of Notepad) also let their text be dragged, and take text and, if no window around them wants the files, their paths.
- Memory streams, monikers and `HSTRING` are supported. WinRT classes and embedding objects from other
  programs are not. The running object table is separate for each program.
- Compound documents (`StgOpenStorage`), such as old `.doc` files, can be opened and created. They are
  kept entirely in memory while open.

**`oleaut32` and `propsys`**
- Support `VARIANT`, `SAFEARRAY`, dates, `PROPVARIANT`, conversions and arithmetic. Numbers and dates
  use the requested language or that of the user.
- Type libraries can be read, created and registered (`LoadTypeLib`, `CreateTypeLib2`), and used to call
  objects by function name (`IDispatch`).
- `OleLoadPicture` opens BMP, GIF, JPEG, icons and metafiles.
- There are no property descriptions.

### Network and security

**`ws2_32`**
- IPv4 and IPv6, with outgoing and incoming connections (`listen`, `accept`), also within the computer
  itself. One socket can serve both (`IPV6_V6ONLY`).
- Overlapped operations can report through an event, a completion port or a function. `AcceptEx`,
  `ConnectEx`, `TransmitFile` and the other extensions are available, except registered I/O (RIO).
- `WSADuplicateSocketW` gives a socket to another program, also to a confined one that could not open it. From
  then on, what each one changes with `setsockopt` or `ioctlsocket` does not reach the other.
- Raw sockets are supported and see whole packets.
- Programs based on `tokio` work, and those based on `libuv`, such as Node and Bun.

**`dnsapi`**
- Asks the DNS server of the network for any kind of record (`DnsQuery_W`), over TCP when the answer
  does not fit in a packet. Nothing is kept from one query to the next, so `DnsFlushResolverCache`, which
  `ipconfig /flushdns` uses, has nothing to forget and always succeeds.
- There are no asynchronous queries (`DnsQueryEx`), dynamic updates or service discovery.

**`iphlpapi`**
- Lists the cards, addresses, routes and connections, and says when they change (`NotifyAddrChange`,
  `NotifyIpInterfaceChange` and the others).
- `GetIpNetTable` and `GetIpNetTable2` give the last 16 computers of the network that have answered.
  `GetIpStatistics`, `GetTcpStatistics` and the others count since windrost started. What windrost does not
  measure is zero.
- `CreateIpForwardEntry`, `DeleteIpForwardEntry`, `SetIpForwardEntry` and their modern versions change
  the routes. Those of `route -p` are in the registry, where Windows has them.
- The DNS servers can be chosen with `SetInterfaceDnsSettings`, and the DHCP address asked for or given
  back. Functions that create addresses one by one are not supported: that is done with
  `netsh`, which only has `advfirewall`, `wlan` and `interface`, the latter with addresses, DNS servers,
  routes to everywhere, name, state and kind of network.

**`wininet` and `winhttp`**
- They use the proxy the user has chosen or the one of the program, also for encrypted connections
  (`CONNECT`), and introduce themselves to it with a name and a password (`Basic`).
- There is no automatic detection and no configuration scripts: `WinHttpGetProxyForUrl` finds none.

**`mpr`**
- Drives are connected to the shared folders of other computers, and can be remembered. There are no
  printers, windows to choose a folder nor packed credentials (`WNetAddConnection4`).
  [Shared folders](#system-limitations) has the rest of the limits.
- `netapi32` shares and lists folders, but does not say who is connected to them nor what they have open
  (`NetSessionEnum`, `NetFileEnum`).

**`crypt32`, `bcrypt` and `wintrust`**
- Server certificates are validated against Mozilla's root certificates and those added to the `ROOT`
  store: signature, dates, usage and name.
- Whether a certificate has been revoked is looked up, if the program asks, in the list that the
  certificate points to (its CRL). It is downloaded over HTTP, is only believed if whoever issued the
  certificate has signed it, and is kept until it expires. OCSP is not used, so for the certificates that
  only offer that, the answer is that it is not known.
- `wininet` always looks it up, and `winhttp` and Schannel only if the program asks. The three
  reject a revoked certificate and accept one of which it is not known, as browsers do. Schannel does so
  even if the program did not ask for that.
- The system stores are kept in the registry, in the format of Windows, for the user and for the
  machine. Those of services, group policy and Active Directory are empty.
- Before changing `ROOT`, that of the user or that of the machine, a window asks. Without an answer nothing
  changes, and the function fails with `ERROR_CANCELLED`. Unlike in Windows, no program can press its
  buttons, and an authority written in the registry without asking is not trusted.
- `.pfx` files are imported with their keys, which `ncrypt` keeps, and exported with AES-256. Those
  without a digest of their content, or protected for a group of a domain, are not opened.
- Messages are signed, checked, encrypted and decrypted, whole or step by step, and certificates, requests
  and lists of revoked ones are signed. There are no signed dates, countersignatures, RSA-PSS or AES-GCM.
  [The whole list](commands-and-certificates.md#what-is-missing) of what is missing is apart.
- An authority with name constraints is not accepted when what is checked is another authority.
- `CryptProtectData` uses a key stored in the user's folder. It protects an encrypted file that is
  copied elsewhere, but not from other programs on windrost.
- `bcrypt` provides hashes, AES, RSA and elliptic curves.
- `WinVerifyTrust` trusts a program if its signature is intact and leads to one of the authorities that
  Microsoft accepts for signing software, whose list comes from the .NET SDK, or to one added to `ROOT`. An expired certificate
  is accepted if a trusted authority vouches that it was signed before. Not trusted: signatures or dates
  with SHA-1 or MD5, and RSA-PSS. A file that is signed in a separate catalog, as drivers are, is checked if the
  program says which catalog it is. There is no list of catalogs in which to look for it, which is how most of the files
  of Windows are signed. It does not know which authorities Microsoft has stopped
  accepting only from a certain date.
- It is the program that asks who decides what to do with the answer: windrost opens unsigned programs
  without warning.

**`ncrypt`**
- RSA and elliptic curve keys: creating, importing, exporting, signing, encrypting and agreeing on a
  key.
- Those created or imported with a name are kept, for the user or for the machine, by
  [a program that guards them](commands-and-certificates.md#the-guardian-of-the-keys). The other programs
  only have their public part, and the user is asked before one uses the key of another.
- `NCRYPT_UI_POLICY` can make a key ask every time that it is used, but not for a password. There is no
  TPM and there are no smart cards.

**`secur32`**
- TLS through Schannel, only as a client.
- Signing in with NTLM, Kerberos and Negotiate, with [sspi-rs](https://github.com/Devolutions/sspi-rs).
  It is in `sspi_rs.dll`, which is loaded the first time a program asks for one of them.
- The program has to give the user and the password, because windrost has none of its own to offer.
- NTLM can also let in those who have an account in this computer. `lsass.exe` checks it, and the program gets their
  credentials and can act as them, but never the password. Kerberos cannot let anyone in, because windrost
  belongs to no domain.
  - As in Windows, what this needs of each password is kept in the disk, encrypted with a key that is also there. That of an
    account that already had a password is not kept until it signs in once.
- A program has to say with which user and password it signs in: those of whoever has signed in to windrost are not
  used on their own.
- `MakeSignature` and `VerifySignature` work with NTLM, but not with Kerberos.
- The Kerberos server is looked up in the DNS of the domain, or taken from the variable `SSPI_KDC_URL`,
  such as `tcp://server:88`. It has only been tested with the test server of sspi-rs, and NTLM against
  itself: neither has been tested with a real Windows server.
- `wininet` and `winhttp` do not use them: they only sign in with a plain password.

**`wininet`**
- HTTP and HTTPS downloads, without a cache or FTP. Cookies with an expiration date are saved, and all of the
  user's programs share them.

**`winhttp`**
- HTTP and HTTPS, waiting or with notifications (`WINHTTP_FLAG_ASYNC`). Each session has its own
  cookies.
- There are no proxies, automatic decompression, WebSocket or HTTP/2, and only Basic authentication.

### USB and Bluetooth

- USB works through xHCI controllers, which is what `cargo xtask run` gives the virtual machine. Only
  keyboards, mice, sticks and Bluetooth and wifi adapters are used, and programs can talk to
  [some others](#system-limitations) on their own. They are plugged into the computer or into a
  hub, with up to five hubs in a row and the first 15 ports of each one. No real hub has been tried yet.
- USB sticks, and the disks and card readers that work like them (bulk-only SCSI), are drives if they have
  FAT32, exFAT or NTFS, with an MBR partition table or none, and sectors of 512 bytes. Only the first partition of
  those is seen. FAT16, GPT tables (except with Btrfs or ZFS) and disc drives are not supported. They have been tested with those
  that VirtualBox and QEMU emulate, not with a real one yet.
- What is written to a stick is saved within a second or so. They have no links and no Recycle
  Bin. If one is unplugged, what was open in it gives an error.
- They have no journal, because it would have no place where other systems did not step on it. Instead, each save
  goes in an order, and waits for the disk between the steps: what is new is written in free space first, then
  what points to it, and what has been deleted is only given as free at the end.
  - On exFAT, a cut leaves each file as before or as after, and at most some space that nobody uses.
  - On NTFS, the volume is marked as in use before the first change, in `$Volume` and its copy, and the mark is
    removed two seconds after the last one, or on ejecting. `$LogFile` is left empty, as `chkdsk` does, so
    that Windows does not apply old changes. This is weaker than a journal: a cut can leave a folder half changed,
    or the record of the file that was being changed. The mark makes Windows check it, and until then windrost only reads it.
- An NTFS volume of another system is only read if it was not taken out well, if Windows is hibernating in
  it, if its `$LogFile` has changes to apply, if it is not version 3.1 or if something in it is not consistent. If a
  damaged structure is found later, nothing else is written. Compressed and encrypted files are not supported.
- Btrfs and ZFS are only read, in the whole disk or in a partition, also of a GPT table: the first one that has one of
  them. They are understood by our own library, `cow/`, and every block is checked with its checksum before
  it is believed; if there is another copy in the same disk, it is used.
  - Names that Windows cannot have change those letters for others from U+F000 on, as WSL does. If two only differ in
    the case, each one opens with its own. Links are followed, and those that start with `/` start from the root
    of the drive. Permissions, owners, extended attributes, sockets and devices are not seen.
  - What a system that was not turned off properly had only in its log (the last seconds that a program had asked to
    save) is not seen. What is in the disk before that is whole.
  - Of Btrfs, the drive starts in the first subvolume, even if Linux opens another one by default. zlib, LZO and
    Zstandard, and all its checksums, are supported. It needs all its data in that disk: RAID1 and DUP do, RAID0 and RAID10 of several
    disks do not. RAID5 and RAID6, zones, and the features `extent-tree-v2` and `raid-stripe-tree` are not supported.
  - Of ZFS, each dataset is a folder of the one it is in, with its name and not where it was mounted. LZ4,
    Zstandard, gzip, LZJB and ZLE are supported. Pools of one disk or a mirror are opened, but not RAID-Z, dRAID nor
    those with several groups of disks, or with a log or a cache of data apart. Encrypted datasets are seen and cannot be entered.
    Snapshots and volumes (`zfs create -V`) are not seen. The checksums Skein, Edon-R and BLAKE3 are not checked.
    Those written by a machine with the highest byte first are not read.
- Formatting is always quick. It only erases the partition of the drive, or the whole stick if it has no table.
  With a GPT table, or several partitions and none that it knows, it refuses. What is written has been checked
  with `fsck.fat`, `fsck.exfat` and `ntfsfix`, not with a real Windows yet.
- Programs eject with `CM_Request_Device_EjectW`, or with `FSCTL_LOCK_VOLUME`, `FSCTL_DISMOUNT_VOLUME` and
  `IOCTL_STORAGE_EJECT_MEDIA`. Those that register a folder with `RegisterDeviceNotification` or
  `CM_Register_Notification` do not prevent it, but they are not asked: the drive goes away and they get `WM_DEVICECHANGE`.
  They format with `SHFormatDrive`. `FMIFS.dll` and the formatting of WMI and VDS are missing.
- Bluetooth has been tested only with a made-up radio, not with a real adapter yet.
- Bluetooth adapters have to be of the standard kind (class E0, 01, 01). Many recent ones also need a
  file, their firmware, each time they are turned on. windrost brings those of MediaTek for MT7902, MT7921,
  MT7922 and MT7925, and loads them, but this has been tested only with a made-up chip. Those of Intel,
  Realtek and others that need one do not work yet.
- Keyboards, mice, loudspeakers and headphones can be used, both those of classic Bluetooth and the
  keyboards and mice of low energy. Any other device can be paired, but there is nothing to do with it.
  There are no gamepads, microphones, calls, file transfers or network through a phone.
- All the sound goes to the loudspeaker while there is one connected, compressed with SBC. It needs a
  sound card in the machine, which keeps the time.
- `bluetoothapis` and `bthprops.cpl` find the radio and the devices, pair with them, connect them and
  read SDP records. They also list the devices of low energy, which Windows leaves out. The dialogs of
  Windows (`BluetoothSelectDevices`), the `BluetoothGATT*` functions, giving services to other devices
  and Bluetooth sockets give an error.
- The keys of the paired devices are in `C:\Windows\System32\config\bluetooth`, without encryption.

### Wifi

- **Only one real card has been tried**, a MediaTek MT7922 inside a laptop: it starts and finds the
  networks around it, but nobody has come into one with it yet. The rest has been tested only with
  made-up cards. There is a driver for these:
  - Inside the computer, by PCI Express, the MT7921 (`14C3:7961`, and `14C3:0608`, the AMD RZ608) and
    the MT7922 (`14C3:7922`, `0B48:7922`, and `14C3:0616`, the AMD RZ616), and also the MT7902
    (`14C3:7902`), the MT7920 (`14C3:7920`) and the MT7925 (`14C3:7925` and `0717`).
    Also the MT7927 (`7927`, `6639` and `0738`) and
    the MT7928 (`7928` and `7935`).
  - By USB, the MT7921 (MT7921AU): those that say `0E8D:7961`, Comfast CF-952AX, Netgear A7500 and
    A8000, and TP-Link TXE50UH. Also the MT7902 (`0E8D:7902`), the MT7927
    (`0E8D:6639`) and the MT7925 (`0E8D:7925`, `0846:9050`
    and `0846:9072`).
  - The older MediaTek MT7612, MT7602, MT7632 and MT7662, inside the computer (`14C3:7662`, `7612` and
    `7602`) and by USB, such as the Netgear A6210 and the adapter of the Xbox: the list is in
    `wifi/mediatek-old/src/usb.rs`. Also the small USB
    adapters with an MT7601 (`148F:7601` and others, in `wifi/mediatek-7601/src/usb.rs`).
  - The MediaTek MT7610, by USB (`148F:7610`, `148F:761A` and `0E8D:7610`) and inside the computer
    (`14C3:7610`), and the MT7630 and MT7650 only inside the computer (`14C3:7630` and `7650`). The driver
    that MediaTek published is for USB, so those inside the computer are the least certain. They do not
    take turns with Bluetooth, which the MT7630 and MT7650 also have. By USB, the MT7630 and MT7650 do not
    work, nor does a card that does not say how its amplifiers are.
  - The Intel AX200 (`8086:2723`), and the AX201, the AX101, the 9560 and the 9461 of the
    processors of the tenth and eleventh generations (`8086:02F0`, `06F0`, `34F0`, `3DF0`, `4DF0`, `43F0`
    and `A0F0`).
  - The Intel AX210 (`8086:2725`), and the AX211, the AX411, the AX201, the AX101, the 9560 and the 9461
    of later processors (`8086:51F0`, `51F1`, `54F0`, `7A70`, `7AF0`, `7F70`, `2729` and `7E40`).
  - The Intel BE200 (`8086:272B`), and the BE201 and the AX211 that go with the processors that say
    `8086:A840` or `8086:4D40`. They are used as if they were an AX210.
  - The Intel cards from before the AX200: 7260 (`8086:08B1`, `08B2`), 3160 (`08B3`, `08B4`), 7265
    (`095A`, `095B`), 3165 (`3165`, `3166`), 3168 (`24FB`), 8260 (`24F3` to `24F6`), 8265 (`24FD`), 9260
    (`2526`, `271B`, `271C`), and the 9560 and the 9461 of earlier processors (`9DF0`, `A370`, `30DC` and
    `31DC`).
  - The Realtek RTL8821C (`10EC:C821` and `B821`), RTL8822B (`B822`), RTL8822C (`C822` and `C82F`),
    RTL8723D (`D723`) and RTL8814A (`8813`), inside the computer. By USB, all of those and the RTL8812A and
    RTL8821A, under many brands: the list is in `wifi/realtek/src/usb.rs`.
  - The Realtek of wifi 6 and 7: RTL8851B (`10EC:B851`), RTL8852A (`8852` and `A85A`), RTL8852B (`B852` and
    `B85B`), RTL8852BT (`B520`), RTL8852C (`C852`) and RTL8922A (`8922` and `892B`), inside the computer, and all but the RTL8852BT also
    by USB: the list is in `wifi/realtek-ax/src/usb.rs`. The Bluetooth of the same card has no turn
    while there is a network of 2.4 GHz and, with the RTL8922A, while it is in use.
  - The Qualcomm Atheros QCA6174 and QCA6164 (`168C:003E` and `0041`), QCA9377 (`0042`), QCA988X (`003C`,
    and `0777:11AC`) and QCA9887 (`0050`), inside the computer. Each board needs its own numbers for the
    radio: if those that come with the firmware do not have them, the card is not used.
  - The Qualcomm WCN6855, QCA2066 and QCA6698AQ (`17CB:1103`), the QCA6390 (`17CB:1101`) and the WCN7850
    (`17CB:1107`), inside the computer, such as those sold as FastConnect 6900 and 7800. Here too, a board
    that is not in its file is not used.
  - The Atheros with an AR5416 (`168C:0023`), AR5418 (`0024`), AR9160 (`0027`) or AR9xxx. Inside the
    computer, the AR9280 (`0029` and `002A`), AR9285 (`002B`), AR2427 (`002C`), AR9287 (`002D` and
    `002E`), AR9380 (`0030`), AR9485 (`0032` and `0037`), AR9580 (`0033`), AR9462 (`0034`) and AR9565
    (`0036`). By USB, the AR9271, such as the TP-Link TL-WN722N of the first version, and
    those with an AR7010.
  - The Ralink of the RT2800 family, inside the computer and by USB, from the RT2860 and the RT2870 to the
    RT5392 and the RT5572, by USB also the RT73 (RT2571W and RT2671) and the RT2570, and inside the
    computer the RT61, RT2560 and RT2460. Many old adapters have one: the lists are in `wifi/ralink/src/adapters.rs` and `wifi/ralink/src/pci.rs`.
  - The Marvell (now NXP) 88W8897 (`11AB:2B38`) and 88W8997 (`11AB:2B42` and `1B4B:2B42`), inside the
    computer, and by USB the 88W8766, 88W8797, 88W8801 and 88W8997 (`1286:2041` to `2044`, `2049`, `204A`,
    `204E` and `2052`). They do not do WPA3, except the 88W8997, which only uses it if the network has no
    other way.
  - Some of Broadcom and Cypress that come into the networks by themselves, inside the computer and by USB.
    windrost brings their firmware, each with its license (`brcm` and `cypress`), except the settings of the
    boards of the GPD Win Pocket, the Xiaomi Mi Pad 2 and the tablets with `CHERRYVIEW D1 PLATFORM`, which are
    only under the GPL version 2: on those three, the BCM4356 is recognised but **does not work**.
- No other card works: neither the other ones of these makers, nor those of the rest. When it starts,
  windrost writes which one there is, if it is inside the computer.
- With these cards, the 2.4 and 5 GHz bands are used, with 802.11n in channels of 20 MHz. In 5 GHz, those of
  MediaTek, those of Realtek except the RTL8723D, those of Qualcomm except the AR9xxx and those of Intel from
  the AX200 on also use 802.11ac and channels of 40 and 80 MHz. The 6 GHz band is not used, and neither are
  the channels of 160 MHz, 802.11ax and 802.11be, so it goes slower than the card can. Those of MediaTek
  send with 20 dBm at most, those of Intel choose it on their own, and those of Realtek follow the table of
  the country that they have written inside. In the channels where not every country lets one speak first,
  they only listen until they hear a network. windrost does not check the
  signature of the frames that put everyone out (BIP), and ignores them.
- Those of MediaTek and those of Intel from the AX200 on sleep when there is nothing to send or receive. The
  others are always awake, which uses more battery.
- If the program of the card fails, it is loaded again. If it keeps failing, after three times in a row it
  is left alone until it is unplugged and plugged in again or, inside the computer, until windrost starts
  again.
- Those of Realtek before wifi 6 that share the antenna with Bluetooth take turns with it. This has been tested only with
  made-up chips, so with both in use either of them could go slowly or be cut off now and then. They search
  channel by channel from this computer, which takes a few seconds.
- If a card of Intel is switched off with a switch or a key of the computer, windrost says so when it starts
  and uses it as soon as it is switched on.
- Networks can be open or have a password, with WPA2 or WPA3. Those that use the old encryption (TKIP)
  only for what they send to everyone, as many routers do to let old devices in, can be used too: what
  goes between the network and this computer is always encrypted with AES. The network is not told if
  something with TKIP arrives badly signed; it is just ignored. Those of companies, which ask for a user,
  and the old ones, with WEP or WPA, are listed but cannot be used. Neither can the open ones that
  encrypt (OWE).
- The driver of each card is a file in `C:`, and only that of the card that there is gets loaded. Without an
  installed system, as when starting from the disc to install it, there is no wifi. A newer one can be looked for in the
  Device Manager.
- Only one card is used for the network at a time, and the cable goes first: with both, wifi can be
  turned on and into a network, but nothing goes through it. If the one of the cable has a driver of Windows, wifi is
  used while there is no cable.
- windrost stays with the access point that it chose until it loses it. It does not change to a better one
  of the same network while it is connected.
- `wlanapi` lists the networks, goes in and out of them, keeps their profiles and tells what happens.
  It does not know the speed of the connection. Sharing the connection, Wi-Fi Direct and the profiles
  for all the users or only for one, which are the same here, are not supported.
- The profiles are in `C:\ProgramData\Microsoft\Wlansvc\Profiles`, with their passwords encrypted for that
  computer. Any program can ask for them, as an administrator can in Windows.

### Multimedia and printing

- Sound comes out, and is recorded, through Intel HD Audio and AC'97 cards, tested only with those that
  VirtualBox emulates, and recording only with a microphone that is silent. All
  the programs are mixed at 48 kHz, with 16 bits and two channels, and are heard about 50 ms later.
- `winmm` plays sound with `waveOut` and `PlaySound`, and records with `waveIn`, in any PCM or floating-point format of up to
  eight channels. There are no system sounds, `mciSendString` or MIDI. Its timers have a resolution of
  10 milliseconds.
- `mmdevapi` is WASAPI in shared mode: `IAudioClient` up to version 3, its clock, and the volume of
  each program and of everything. There is no exclusive mode, and recording what is being played
  (loopback) gives an error, as does asking for the volume of the microphone
  (`IAudioEndpointVolume`). A program is not notified of the volume changes that another one makes.
- The volume of everything, and whether both sides sound the same, are still there after a restart. That of each program is not.
- `dsound` is DirectSound 8: buffers of any PCM or floating-point format, notifications, duplicates,
  and 3D sound with distance, cones and the Doppler effect. It has no effects (`SetFX`), the primary
  buffer cannot be written to, and it says that there is nothing to record with, even if there is.
- `xaudio2_9` is XAudio2, with X3DAudio, the volume meter and the reverb of its effects, and the four
  of `CreateFX`. `xaudio2_8`, `xaudio2_9redist`, `xaudio2_7`, `x3daudio1_7` and `xapofx1_5` lead to
  it, and the classes of version 2.7 are registered. It plays PCM, floating point and Microsoft ADPCM,
  but not xWMA or XMA. The reverb is not the same one as on Windows, and sounds different.
- `mfplat` is Media Foundation, and plays video. The processor decodes it, never the graphics card:

  | | What can be played |
  |---|---|
  | Files | MP4, MOV, MKV, WebM, AVI, MP3, AAC, FLAC, Ogg and WAV, from the disk or over HTTP |
  | Video | H.264, H.265, VP8, VP9, AV1, Motion JPEG and uncompressed |
  | Sound | AAC, MP3, Opus, Vorbis, FLAC, ALAC, ADPCM and uncompressed |

  - Programs can use the source reader (`IMFSourceReader`), a session (`IMFMediaSession`) with its
    topology, `mfplay` (`IMFPMediaPlayer`), the player of the browsers (`IMFMediaEngine`), or the
    decoders one by one (`IMFTransform`). Images go to a window, to a Direct3D 11 texture or to a
    function of the program.
  - WMV, WMA, MPEG-1, MPEG-2, DivX, AC-3, transport streams (`.ts`) and protected content cannot be
    played, and say so with the usual error.
  - H.264 at 1080p and 30 images per second plays at its pace in VirtualBox with four processors.
    Larger videos have not been tested.
  - Changing the speed also changes the pitch of the sound. It cannot go backwards.
  - Several files at once in a session, one stream to several outputs, effects, and the pieces that a
    web page gives (`IMFMediaSourceExtension`) are not supported.
- Media Foundation neither records nor encodes, and there is no DirectShow (`quartz`).
- Programs see the USB cameras through Media Foundation (`MFEnumDeviceSources`), once their driver is there: see
  [System limitations](#system-limitations). One program at a time, without brightness, zoom or the other controls, and
  without photos apart from the video. Programs that only use DirectShow or Video for Windows do not see them.
- There is one printer, **Guardar como PDF**, which asks where to save the file. Each page is stored as
  an image at 300 dots per inch, so its text cannot be searched or copied.
- Real printers are not supported, and programs cannot send data straight to the printer. There is no queue of jobs: the
  service `Spooler` is in the list only for the programs that look for it.

## 3D graphics

windrost does not use the graphics card. The processor draws everything:

| API | Implementation |
|---|---|
| Direct3D 8, 9, 10 and 11 | [DXVK](https://github.com/doitsujin/dxvk), which translates it to Vulkan |
| Direct3D 12 | [vkd3d-proton](https://github.com/HansKristian-Work/vkd3d-proton), which also translates it to Vulkan |
| Vulkan 1.4 | lavapipe, from Mesa, through windrost's own `vulkan-1.dll` |
| OpenGL 4.6 | llvmpipe, from Mesa |

There is a test program for each one, which draws a rotating triangle:

```powershell
cargo xtask build
cargo xtask run target\x86_64-pc-windows-gnu\usuario\direct3d.exe
cargo xtask run target\x86_64-pc-windows-gnu\usuario\direct3d12.exe
cargo xtask run target\x86_64-pc-windows-gnu\usuario\vulkan.exe
cargo xtask run target\x86_64-pc-windows-gnu\usuario\opengl.exe
```

- `d3dcompiler_47.dll` compiles vertex, pixel, geometry and compute shaders, from model 2.0 to 5.1, and
  answers `D3DReflect` and `D3DDisassemble`. Programs that import `d3dcompiler_43.dll` or
  `d3dcompiler_46.dll` get the same one. It cannot do hull and domain shaders, `double`, effects
  (`fx_*`), shader libraries (`lib_*`), or loops of unknown length in `vs_2_0`. The `*_level_9_*`
  targets only include the Direct3D 10 version of the shader. It also writes root signatures, from
  `[RootSignature]` or with `rootsig_1_0` and `rootsig_1_1`. Shaders with `SV_StencilRef` or rasterizer
  ordered views compile, but none has been drawn yet.
- `d3d10.dll` is missing. Direct3D 8 and 10 have not been tested.
- Direct3D 12 has feature level 11_1 and shader model 6.0, without ray tracing or mesh shaders. Programs
  that ask for level 12_0 will say that the card does not support it. Creating the device takes from 2
  to 7 seconds. Our test program has been tried, and miro and Rustyard, which use
  `wgpu`.
- Libraries placed next to a program, or installed with `gestor`, take priority over the included ones.
- windrost sets `GALLIVM_PERF=nopt`, which halves shader compilation time so that programs open sooner.
  In exchange, drawing was 6 to 10% slower in the triangle tests. To favor drawing speed, run
  `set GALLIVM_PERF=` in the console before starting the program.
- For DXVK messages, set `DXVK_LOG_LEVEL=info`. They are written to a file in the current folder. For
  those of vkd3d-proton, set `VKD3D_DEBUG=warn`, and `VKD3D_LOG_FILE` with the name of the file.
- The Mesa binaries come from [build-mesa](https://github.com/mmozeiko/build-mesa), which builds them
  on GitHub.

## Fonts and icons

- Windows use Selawik, with the metrics of Segoe UI. The console and fixed-width text use Cousine, with
  the metrics of Courier New. Symbols that they lack come from Noto Sans Symbols. There are no color
  emoji.
- Programs that ask for Arial or Times New Roman get Arimo and Tinos, which have the same metrics. They
  are in `C:\Windows\Fonts` with the file names of Windows, such as `arial.ttf`, and so is Selawik, as
  `segoeui.ttf`.
- Those that ask for Calibri, Cambria or Georgia get Carlito, Caladea and Gelasio, from the
  [font pack](user-guide.md#the-font-pack), which have the same widths. If you install the real ones, they
  are used instead.
- Italics are drawn by slanting the regular font in Segoe UI and Courier New. The rest use their own, if
  they have it.
- GDI, GDI+ and DirectWrite also find any other font in `C:\Windows\Fonts`. A program sees those there
  were when it first looked for one: there is no notice of new ones. `gdi32` only tells regular from
  bold, so of a family with more weights it is better to ask for each one by its own name. The registry does
  not have the list of installed fonts.
- Programs can add their own fonts (`AddFontResource`), which only they can see.
- Programs that use "Segoe Fluent Icons" or "Segoe MDL2 Assets" get equivalents from
  [Fluent UI System Icons](https://github.com/microsoft/fluentui-system-icons). Only the icons listed in
  `usuario/gestor/iconos.txt` are included, and `dwrite` does not use this font.

## Notes on specific applications

The [README](../README.md#application-compatibility) has the summary of results.

- **miro:** opens PDF files and shows its menus. It draws with `wgpu`, which picks Direct3D 12, on lavapipe,
  which needs a processor with F16C, and takes a few seconds to show the first page.
- **arke:** creates, copies, renames, deletes and opens files, and lets you choose the program to open
  them with. It uses about 110 MB of memory.
- **SumatraPDF:** opens PDF files, changes pages, searches and shows its menus. Printing from it is untested. Other
  formats have not been tested.
- **FileZilla:** opens, shows the folders of this computer and tries to connect. Transferring files
  with a real server has not been tested. The links in its welcome dialog are too narrow.
- **PhotoCraft:** can be installed from Rustyard as an `.msi` and takes up about half a gigabyte. When
  it warns "Switched to CPU rendering", close the message with Escape. If you choose "Keep Using CPU",
  it will no longer open, because that mode needs Direct3D 12. To fix it, delete
  `AppData\Roaming\Photocraft`.
- **skim:** needs a list from another command, so use it from a shell such as `brush`: `ls | sk`.
- **just:** add `set shell := ["bash", "-c"]` to your `justfile`.
- **procs and bottom:** show processes and usage, but not which program owns each network connection,
  temperatures or the activity of each disk.

## Git and Bash

`bash` is brush and `git` is Grit, both with changes for Windows (`terceros/`). They have been compared
with the real ones, on Linux and with Wine, and tested in windrost.

- **git:** creating, committing, branches, merges, rebase, stash, tags, worktrees, submodules, hooks,
  and cloning, fetching and pushing to a folder and by HTTPS give the same commits as git 2.43. Some
  messages are worded differently.
- **git by SSH** needs `gestor install puressh`, and has not been tested. Neither have servers that
  ask for a user and password.
- There is no git-lfs, `gitk`, `git gui` or window for the passwords.
- As in Git for Windows without the rights to create them, links are written as normal files with
  where they point inside, and `git` still knows that they are links.
- **bash:** `$PWD` and `pwd` are Windows paths (`C:\Users`), not `/c/Users`. `wait -n` and `wait -p` are
  missing. Everything that runs with `&` has a number in `$!`, but when it is `bash` itself that runs
  it, that number is not in `ps`.
- **awk:** passes 277 of the 316 tests of GNU awk that the real one passes in the same conditions. It
  lacks arrays inside arrays, `@include`, `|&` and extensions.
- **Not included, from what Git Bash has:** `perl`, `vim`, `nano`, `openssl`, `gpg`, `zip`, `diff3`, `sdiff`,
  `egrep`, `fgrep`, `stty` and `reset`.

## System limitations

**Processors and scheduling**
- Up to 64 processors, in a single group. All threads share one table and one lock, but
  it is held for a moment: only the threads that are ready, or that wait for what has just happened, are
  looked at.
- In VirtualBox, programs do not use the last processor unless they ask for that one alone. VirtualBox
  keeps the clock of the machine there, and on top of Hyper-V a program that never calls the system almost
  stops it. With a single processor, that can still happen.
- The first processor handles all device interrupts.
- There is no priority inheritance for mutexes. Instead, a thread that has waited one second runs
  briefly ahead of the others. The real-time class is limited to high priority.

**Memory**
- Memory is only used when it is touched, and programs share the pages they read from executables.
  When memory runs short, the pages of the programs that have gone longest without being used go to
  `C:\pagefile.sys`, and come back when they are touched. It grows as needed, up to the size of the
  memory or a quarter of what is free on the disk. What it holds stays on the disk after powering off,
  unencrypted, until the next start. Memory shared between programs, that of executables and the kernel's
  do not go there, and with `C:` in memory there is no page file.
  Its size is chosen [in Settings](user-guide.md#page-file) or in `PagingFiles`, in the registry, as on Windows, and
  `EnumPageFiles` says how it is. Unlike there, it can only be on `C:`, there is only one, it reaches 4095 MB at
  most, and it does not keep what was in memory when the system fails.
- What is read from the disk of `C:`, or written on it, stays in the memory that nobody uses, and what is read
  in order is read in advance. That memory counts as free, and is given to whoever asks for it before anything
  goes to the page file. Writing does not wait in it: it reaches the disk at once, as without it. There is no cache
  for USB sticks, the folders of other computers or `C:` in memory.
  - `GetPerformanceInfo` and `GetSystemFileCacheSize` say how much it has. `SetSystemFileCacheSize` empties it or limits it;
    it cannot have a least size.
  - `PrefetchVirtualMemory` brings what comes from a file, and not what is in the page file.
  - The notifications of `CreateMemoryResourceNotification` come when programs start going to the page file, and when
    there is three times that much free.
- `SysMain` notes down which programs are used the most, with their libraries, in `C:\Windows\Prefetch`, and brings them to
  the cache some 20 seconds after starting. It uses up to a quarter of the memory, while half of it is free.
  `EnableSuperfetch`, in `PrefetchParameters` of the registry, turns it off with a zero, from the next start. The file is not one
  of the `.pf` of Windows, memory is not compressed, and there is no ReadyBoost.
- windrost keeps using Limine's page tables and does not reclaim their memory.

**Disk and files**
- `C:` is on an IDE, SATA (AHCI), NVMe or VirtIO disk, with sectors of 512 bytes. Only the first one of each kind
  of controller is looked at, and it has to be one that windrost has formatted, with an MBR partition table.
  A system [installed on a disk](user-guide.md#installing-it-on-a-disk), which has a GPT one, looks at all
  of them until it finds its own partition. If the main table is damaged, the backup one is used, without repairing
  it. Of IDE there is only the first disk, and of VirtIO, those of the first controller. It handles one
  request at a time, with DMA when available. On NVMe, up to eight reads of the contents of files are done at
  once, also while something is being written.
- Writes are only let through to the partition of windrost and to its journal, in the gap before it or, with GPT, at its end. This does
  not protect the other disks from a fault in the kernel or in a driver. It has only been tested in virtual
  machines: do not start windrost on a computer with data that you cannot lose.
- The folders that VirtualBox shares are network drives. Programs cannot be told what changes in them
  (`ReadDirectoryChangesW` gives an error), and there are no links in them.
- There are symbolic links to files and folders, and junctions, which file listings show as links. There
  are also hard links on `C:`. Those of a disk that is still FAT32 are seen by other systems as ordinary files, and
  it has no hard links.
- `C:` is NTFS 3.1, written from its public documentation and checked against ntfs-3g, not against a real Windows
  yet. Files can be over 4 GB. Permissions are not enforced, `$LogFile` is not used (what protects the disk is
  windrost's own journal, out of the volume), compressed and encrypted files are not supported, and sparse ones can only be read.
  Disks that an earlier version formatted stay FAT32.
- The date of a folder changes when something in it is created, deleted, moved or renamed. On FAT32 (USB
  sticks and those old disks) it is kept in steps of two seconds: a program that compares it to know if its
  list of files is still good, such as Python, does not notice a second change within the same step. NTFS
  does not have that problem. The root of a FAT32 drive has no date.
- Named pipes only connect programs on the same computer, cannot be listed, and do not support
  impersonation.

**Network**
- Cards with a cable: those of Intel from the PRO/1000 to the I219, I211 and I226; those of Realtek from the
  RTL8169 to the RTL8168/8111, RTL8125 and RTL8126; AMD PCnet; and VirtIO. They interrupt when something
  arrives; if their interrupts do not get through, they are checked one hundred times per second.
  - None has been tested on a real computer. In virtual machines, the PRO/1000, 82574, 82576, PCnet and VirtIO
    have, and the rings of those of Realtek, with an RTL8139C+. How the rest start has only been tested with
    made-up chips.
  - The RTL8127, of 10 gigabits, is missing, and so are the chips of Intel from before the 82577 that are part
    of the chipset.
  - Only one is used at a time. If its cable leads nowhere for eight seconds, the next one is tried. Until its
    turn comes, Device Manager shows the other one without a driver.
  - The files with which Realtek corrects its chips are not loaded: the firmware of the computer usually
    loads some of them.
- IPv6 addresses come from the router or from DHCPv6. The VirtualBox network has no IPv6, so outside the
  computer itself it has only been tested in the kernel, between two simulated computers.
- The firewall belongs to the kernel and starts on: nothing comes in without a rule, except the replies to
  what was asked for and what comes from the computer itself. `firewall.exe` and `netsh advfirewall` change
  it. Compared with the one in Windows:
  - It has the same three profiles, but the computer is never in a network of a domain.
  - It does not ask when a program starts listening: what it blocks is in its list, and can be allowed from
    there.
  - Rules cannot mention services, interfaces, local addresses, ICMP types or IPsec.
  - What arrives at raw sockets, such as the echoes of `ping`, is not filtered. What they send is.
  - Only programs with [the rights of an administrator](user-guide.md#user-account-control) can change the
    rules. The others can read them.
  - The programming interfaces that installers use, such as `INetFwPolicy2`, are not there.
- `firewall.exe` also runs on Windows, where it uses `INetFwPolicy2` and the events of the Windows Filtering
  Platform. This has only been tested on Wine, with libraries that imitate them.

**Security**
- There are accounts and local groups, which the functions of `netapi32` and `advapi32` manage. Each account has its
  identifier, its folder in `C:\Users` and its `HKEY_CURRENT_USER`, and the kernel does not let one use the
  files, the processes, the named objects or the registry of another, unless it is an administrator with its rights. Compared
  with Windows:
  - windrost comes with one account, `usuario`, which is an administrator, has no password and cannot be deleted. There is no
    `Administrator` or `Guest`, and of the groups, only `Administrators` and `Users`.
  - Only one account can be signed in at a time. `runas /user` does open programs of another one in the same
    desktop.
  - An account without a password can only be used from the sign-in screen, as Windows does by default.
  - After ten wrong passwords in a row, nobody can sign in with the account from a program or the network for ten
    minutes. In the sign-in screen it only has to wait, longer each time. `net accounts` changes this, the expiration and the minimum length.
    There are no hours, and of the history only the password that there is now counts.
  - The local policy has the rights of each account, which the `Lsa*` functions change, and the secrets of the services. The rights to
    sign in and the privileges are applied. There is no window to change them.
  - Logon scripts, home folders and roaming profiles are kept, but not used.
  - There are no domains, nor Microsoft accounts.
  - The passwords are kept with Argon2id, in a folder that only the system reads. What NTLM needs of them is there too, and it is
    much easier to guess a password from it. They do not encrypt the disk: whoever takes it can read everything.
- The files of `C:` have an owner, permissions and an integrity level, which the kernel checks when they are
  opened, run, renamed or deleted. They are not in the volume as Windows keeps them, but in a file of
  the system, and only what somebody has changed is kept. Compared with Windows:
  - What a file inherits is worked out each time, so a change in a folder reaches everything inside at once, also
    with `SetFileSecurity`, which on Windows only changes the folder.
  - What is moved keeps what it inherited in its old folder, as on Windows, until its permissions or those of its new
    folder change. Explorer does give it those of the new folder, also as on Windows. What the programs of the system
    move, and what goes to a place whose permissions windrost decides, such as `Program Files` itself, takes those
    of its place.
  - `TrustedInstaller` owns the root, `C:\Windows`, `System32`, both `Program Files` and the files that windrost
    brings in them. The other folders inside are of the administrators. The folder of the guardian and the files
    that windrost depends on cannot be changed, not even by taking them.
  - If the user can no longer use one of the main folders or read one of those files, it gets its permissions back
    when the computer starts. Windows does not do that.
  - `sfc` compares the files with the digests of the image, and the kernel repairs them when it starts. There is no
    `CBS.log`: it names them itself. `sfc.dll` tells the installers which ones they are.
  - `secedit` only gives the files their first permissions back: not those of the registry, nor other templates.
  - A file with several names (hard links) can only be used as all of them allow, because each one inherits from
    its own folder. On Windows, what it has is the same with any name. Deleting one of its names is different: as on
    Windows, it is enough that the folder of that name lets it.
  - The programs of the system get around them, and an administrator can always make something theirs.
  - There are no rules with conditions or for a type of object. The other drives have no
    permissions, and those of processes, events, pipes and the like cannot be changed.
  - They are also written in the NTFS of `C:` (`$Secure`), so another system that opens the disk sees the same
    owners, rules and levels. This has been checked with ntfs-3g; it has not been tested on a real Windows, so
    make a copy of the disk before trying it.
  - What Windows changes while it has the disk is taken in at the next start. Changes by a system that does not
    write the log of NTFS, such as ntfs-3g, are not noticed and may be lost, and so are those made to a disk that
    left with permissions still to be written. Conditional rules and those of objects are not understood: that
    file keeps what it had.
  - When a folder with many files changes, those files get theirs in the disk a little later. windrost itself
    uses the new ones at once.
- The keys of the registry have an owner and permissions too, which are changed in `regedit` or with
  `RegSetKeySecurity` and `SetNamedSecurityInfo`. As on Windows, the first one changes only that key, and the
  second one also what is inside.
  - Giving a key to somebody else needs `SeRestorePrivilege` turned on, and taking it, `SeTakeOwnershipPrivilege`.
  - Restoring or unloading a key is refused while one inside is open, but only those of the same program are known.
  - Writing is checked by `regserver.exe`, which no program gets around. **Reading is only refused by the
    library**: a program that reads the file of the registry on its own sees everything.
- Files and keys have audit lists, and what they ask for is noted in the log of security if the policy of `auditpol`
  says so. As on Windows, at first nothing is audited, and only an administrator can see or change any of it.
  - Noted: what is opened (4663), what is refused (4656), what is deleted (4660), changes in the values of the
    registry (4657), in the policy (4719) and the clearing of the log (1102). The kernel says which program did it.
  - A file is noted **when it is opened**, with everything that was asked for, and not the first time it is used.
  - Keys are noted by the functions of the program itself: one that reads or writes the file of the registry on its
    own is not noted.
  - The numbers of the handles and of the session are not those of Windows.
  - Of the subcategories, only "File System", "Registry" and "Handle Manipulation" are chosen. As on Windows,
    what is refused is only noted with the last one too. The closing of handles (4658) is not noted. What services audit, changes in the policy
    and the clearing of the log are always noted. Nothing is noted for the others: there are no logons or processes.
  - There are no policies for each user, nor an audit of all the files at once (global lists).
- Programs do have integrity levels, as on Windows, and the kernel enforces them. The desktop and what it
  opens run at the medium level, and the high one, that of an administrator, has to be asked for with
  [User Account Control](user-guide.md#user-account-control). What a program opens inherits its level.
  - At the medium level, a program cannot change `C:\Windows`, `C:\Program Files`, the shared Start menu, the
    root of `C:` nor what the registry has outside `HKEY_CURRENT_USER`, except for the time zone. It can
    still change the files of the user, including the programs that are among them. As on Windows, that
    makes User Account Control a help rather than a barrier: whoever controls one of those programs can wait
    until the user opens it as an administrator.
  - At the low level, it can only write in `AppData\LocalLow` and `AppData\Local\Temp\Low`. It can
    still **read** every file and use the network, as on Windows.
  - Neither of them can change the processes, named objects, pipes or windows of a program of a higher
    level, read its memory or change the time, the network or the firewall. They cannot open raw
    sockets either.
  - At the medium level, a program can change the screen, simulate keys and the mouse (`SendInput`) and listen
    to the keyboard of the others (`WH_KEYBOARD_LL`). As on Windows, what it simulates does not reach the
    windows of a higher level, and it does not hear what is typed in them. Here it does hear Alt+Tab and what
    goes with the Windows key, which are for the desktop. At the low level it can do none of this.
  - `WH_CBT`: a program knows which windows its threads create, destroy and activate, and can prevent it.
    Programs made with MFC need it for each window. The other notifications of this kind are missing.
- Above all of them there are only five programs of the system. The kernel opens them when they are needed, except the last one,
  which is a service.
  Nobody else can change their files, open their processes or answer what they ask:
  - `keeper.exe` has [the private keys](commands-and-certificates.md#the-guardian-of-the-keys).
  - `consent.exe` asks the user whether a program can have the rights of an administrator.
  - `services.exe` starts the services and the scheduled tasks. Only administrators can change them.
  - `regserver.exe` writes in the registry for the programs that are not administrators, only in what belongs
    to the user.
  - `touchscreen.exe` does what the fingers on the screen ask for, also in what `consent.exe` asks.
- User Account Control:
  - The manifest (`requireAdministrator`, `highestAvailable`), the `runas` verb of `ShellExecuteEx`,
    `__COMPAT_LAYER=RunAsInvoker` and the `RUNASADMIN` layer of the registry work. `CreateProcessW` fails with
    `ERROR_ELEVATION_REQUIRED` (740), and `TokenElevationType`, `TokenElevation` and `TokenLinkedToken` say what
    they do on Windows.
  - `uiAccess="true"` only counts for the programs in `C:\Windows\System32`, such as `osk.exe`: `ShellExecuteEx` opens
    them without asking, with the level 0x2100, and what they fake with `SendInput` reaches the windows of the
    administrators, but not what `consent.exe` asks. Programs of the medium level cannot send them messages. In
    any other folder it is ignored, even with a signature.
  - Of the policies, `PromptOnSecureDesktop` is obeyed, and `ConsentPromptBehaviorAdmin` only for not
    asking (0): any other value asks. `EnableLUA` can be read, but turning it off does nothing.
  - An installer without a manifest is not recognized by its name, and the files and registry entries that an
    old program tries to put in the folders of the system are not sent to `VirtualStore`: it fails.
  - No program of the system is opened with those rights without asking (`autoElevate`).
  - A program is opened with a clean environment, and not with that of the one that asks, so that it cannot be
    deceived with variables.
  - There are no elevated COM objects (`Elevation:Administrator!new:`), and `sudo --inline` is refused: any
    program can type in a console that is not of an administrator.
- Handles keep the access that was requested, and each operation checks it.
- Programs and libraries that allow it are loaded at a random address, which changes each time. The
  kernel is always at the same one.
- Nobody has audited any of this. There may be ways around it.

**Services and scheduled tasks**
- `services.exe` is the service manager: services of their own or that share a process, dependencies, delayed
  start, what is done when they fail, and the warning before shutting down.
  - The programs that the services run have at most the rights of an administrator, also those of
    `LocalSystem`. `LocalService` and `NetworkService` have those of any other program.
  - Those that are a DLL are run by `svchost.exe`, with the same registry keys as in Windows: the groups of
    `Svchost` and the `ServiceDll` and `ServiceMain` of each one. The `CoInitializeSecurityParam` and the like of
    a group are ignored.
  - Each one says who can use it, and `services.exe` enforces it: `sc sdshow` and `sc sdset`. It looks at it in
    each request, and not only when the service is opened. Services have no audit lists. The permissions of the manager
    itself cannot be changed.
  - A service can open windows on the desktop, which on Windows are not seen.
  - What Windows does with a service and windrost does without one is also in the list, always running, for the
    programs that look for it or need it: `RpcSs`, `DcomLaunch`, `Dhcp`, `Dnscache`, `BFE`, `mpssvc`, `Audiosrv`,
    `CryptSvc`, `SamSs`, `PlugPlay`, `DeviceInstall`, `SysMain`, `Spooler` and others, and the drivers `Tcpip`, `NDIS`, `AFD` and `NetBT`. They cannot be stopped,
    changed or deleted, and they are not in the registry. `RpcSs` being there does not mean that there are calls between programs.
- The task scheduler is part of it. Tasks are kept in `C:\Windows\System32\Tasks`, in the format of Windows, and
  can be made with `schtasks` or with the objects of `taskschd.dll`.
  - They start at a time, at startup, at logon, when they are registered, when the computer is idle, with an event
    of the log, whose values can be passed to the program, or with a change of session. There is only one
    session, so of those changes only locking and unlocking it happen.
  - Each task and each folder says who can see it, run it, change it and delete it. It is changed with the
    objects of `taskschd.dll` (`SetSecurityDescriptor`): the window does not show it.
  - A program that is not of an administrator can register a task that asks for the highest rights, as on Windows,
    but windrost runs it without them: otherwise it would be a way around User Account Control.
  - What happens to them is in the log `Microsoft-Windows-TaskScheduler/Operational`, which is their history.
  - They open programs. They do not call COM objects, send mail or show messages. `WakeToRun` does nothing.
  - Scripts can use the objects by name, from `Schedule.Service`, but these do not describe their types
    (`ITypeInfo`), and the numbers of their members are not those of Windows.
  - `mstask.dll` has the objects of before Windows Vista (`ITaskScheduler`, `ITask`, `ITaskTrigger`), but not the
    pages of the properties: `EditWorkItem` opens the window of the tasks.
- `mmc.exe` only has five consoles: `services.msc`, `taskschd.msc`, `eventvwr.msc`, `devmgmt.msc` and `lusrmgr.msc`. The one of the tasks creates them,
  changes them, imports and exports them, makes and deletes folders and shows the history of each one.

**Devices**
- `setupapi` and `cfgmgr32` tell the programs which devices there are: PCI, USB, disks, processors, screen,
  keyboard, mouse, sound, network and serial ports. Each one has its IDs, its class, its place in the tree, its driver,
  its resources and its problem, with the numbers of Windows.
- Programs find and open two kinds of USB devices. They read, write and control them with `CreateFile`, also
  asynchronously, and it fails with `ERROR_DEVICE_NOT_CONNECTED` once it is unplugged:
  - Those of HID that windrost does not use itself (game controllers, displays, security keys), with `hid.dll`
    (`HidD_*` and `HidP_*`). Keyboards and mice are not among them.
  - Those that say that they are for WinUSB, with the descriptors of Microsoft (1.0 or 2.0), with `winusb.dll`.
    The others need an `.inf` that gives them WinUSB, like those of many boards and phones: see below.
- Of those, only the first alternate setting of each interface works, and WinUSB gives no isochronous transfers. Some
  policies of WinUSB fail with `ERROR_NOT_SUPPORTED`, and `HidP_GetExtendedAttributes` and the conversion to
  keyboard codes are not there. Programs without rights (low integrity) do not open them.
- The other kinds of interface (`GUID_DEVINTERFACE_USB_DEVICE`, `COMPORT`, `DISK`...) come out empty. It has been
  tested with devices made up in QEMU, not with real ones yet.
- The drivers of windrost are inside the kernel, except that of the touch screens (see below). Giving another one to a device that has one of them fails with
  `ERROR_NOT_SUPPORTED`. Of those devices, the network card, the sound card, the USB controllers and what is plugged
  into them can be disabled, and it is remembered. The others fail with `ERROR_NOT_DISABLEABLE`: the disks, the screen,
  the processors, the internal WiFi card and, as in Windows, the USB keyboards and what they are plugged into.
  - The kernel remembers it in `C:\Windows\System32\config`. `ConfigFlags`, in the registry, is only a copy: writing it
    there does nothing.
  - A device that a program has open, or a stick with a file open, is not disabled: it fails with `CR_REMOVE_VETOED`.
    Windows would leave it for when the computer is restarted.
  - Programs that are playing when the sound card is disabled go on, in silence.
- Touch screens are driven from outside the kernel, by the service `TabletInputService` (`touchscreen.exe`), which reads
  them as any program would. It only knows those that describe their contacts as HID asks, by USB or through I2C.
  The kernel finds the latter in the ACPI tables without running their code: an address that the firmware
  writes there when it starts is not seen. Those of an Intel processor have to be asked all the time, because how its
  pins interrupt is not known.
  - A window gets `WM_POINTERDOWN` and the others, with `GetPointerInfo`, `GetPointerTouchInfo` and their frames. As
    in Windows, if it leaves the first one to `DefWindowProc` the fingers become a mouse. That is decided by the
    first finger, for all those that are on the screen with it. One that takes more than half a second to answer also gets a
    mouse.
  - A window with `RegisterTouchWindow` gets `WM_TOUCH`, with one finger in each message.
  - How large a finger is, how hard it presses, predicted positions and pens are not given. There is no
    `WM_GESTURE`, `EnableMouseInPointer` nor `InjectTouchInput`. The mouse messages that come from a finger cannot
    be told from the others with `GetMessageExtraInfo`.
  - `GetSystemMetrics(SM_MAXIMUMTOUCHES)` is always 10 if there is a touch screen.
  - The service has the level of the system, unlike the others: what a finger does has to reach any window, as what the
    mouse does.
  - A window that answers `WM_TABLET_QUERYSYSTEMGESTURESTATUS` with `TABLET_DISABLE_PRESSANDHOLD` has no right button by
    holding. With `TABLET_DISABLE_PENTAPFEEDBACK` too, each finger presses as soon as it arrives.
- The PCI and USB devices that windrost does not drive can have a driver of Windows, installed from its `.inf` with `newdev`,
  `setupapi`, `pnputil` or the Device Manager:
  - The store is where Windows has it (`DriverStore\FileRepository`, and `oem0.inf` in `C:\Windows\INF`). The best driver
    is chosen by its IDs and then by its date and version, and a device without one gets it when the computer
    starts or when it is asked to look for changes.
  - Of an `.inf`, the sections that are followed are `Models`, `CopyFiles`, `AddReg`, `DelReg`, `ClassInstall32`, `.HW` and
    `.Services`. `Include` and `Needs`, which take pieces of the files of Windows, only work for WinUSB. Co-installers,
    filters, `.Interfaces` and extension drivers are ignored.
  - Of a USB device that has several functions, each one that windrost does not use can have its own driver, with its
    `MI_`. An `.inf` that only asks for WinUSB has no driver: programs use the device with `winusb.dll`, by the first
    GUID of `DeviceInterfaceGUIDs`.
  - Before adding one to the store, its signature is checked: the catalog (`.cat`) that the `.inf` names has to have
    the hash (SHA-256) of each of its files, and be signed by someone who is trusted for programs. If it is not, a
    box says so and asks whether to install it anyway, as Windows 7 did, also with `pnputil`. Programs that ask for
    nothing to be asked (`SetupSetNonInteractiveMode`) get the error.
  - **A driver that is not signed can be installed**, which 64-bit Windows does not allow. One that is signed by any company
    that is trusted installs without asking, not only those of Microsoft, and it is only checked when it is added, not each
    time that it starts. Revoked certificates are only known if they already were.
  - `DiRollbackDriver` goes back to the driver that the device had before, once. There is none if it has been removed
    from the store.
  - Drivers of printers and those without a device (`root\...`) are added to the store but not
    installed.
  - In the Device Manager, *Search automatically for drivers* also looks on the Internet: in a catalogue of drivers
    of windrost, not in Windows Update.
    - When there is a device without a driver, `drvinst.exe` looks for one there on its own, and waits for the network
      if there is none. It only installs those that windrost signs, without asking; the others, whoever signs them, are
      left for the Device Manager. With `SearchOrderConfig` at 0, in
      `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching`, it does not look for any.
    - `sd_host`, for the card readers inside the computer (`PCI\CC_0805`), makes a drive of the SD card. It is not
      published yet, and it has only been tested with that of QEMU. It goes at 50 MHz at most, without the faster ways
      of the newer cards (UHS), and it does not know eMMC. The readers that are plugged in by USB need no driver.
    - `usb_camera`, for the USB cameras (`USB\Class_0E`), also those inside laptops. It is not published yet, and it
      has only been tested with a simulated one. It gives the formats YUY2, NV12 and Motion JPEG; infrared cameras and
      those that send their images by bulk do not work.
    - `amd_microphone`, for the microphones of the laptops with a processor of AMD that are connected to its audio
      coprocessor. Only for the Lenovo Yoga 7 14ARB7, which is the one where it is known that they are there. It is not
      published yet, and it has only been tested with a made-up coprocessor. With it, what comes in through the sound
      card, such as the microphone of a headset, is not recorded.
    - The key of windrost only counts for drivers. What it signs is not trusted as a program.
    - It is in [windrost-drivers](https://github.com/dcapape/windrost-drivers), and it has few: random numbers,
      memory balloon, serial ports and `pvpanic` of QEMU, by Red Hat, and a link to Google's for Android phones, tested only with a
      simulated one. `Catalog`, in `HKLM\SOFTWARE\windrost\Drivers`, can have the address of another one.
    - Each driver says from which version of windrost it works. One that needs a later version is not downloaded: the
      Device Manager says which version it needs. A line of the list that is not right is left out.
    - The list of drivers is downloaded whole and looked at here, so the server is not told what the computer has.
    - It only downloads with HTTPS, and a package whose SHA-256 is not that of the list is not opened. Its signature is
      then checked like that of any other.
  - `SetupDiBuildDriverInfoList` lists the drivers that are good for a device, from the store or from one `.inf`. It does not
    list all those of a class (`SPDIT_CLASSDRIVER`) nor those of a folder, so a device cannot be given a driver that does
    not know it.
  - Programs cannot read an `.inf` in pieces (`SetupOpenInfFile`).
- `services.exe` notes the devices down in the registry (`HKLM\SYSTEM\CurrentControlSet\Enum`). Those that are
  unplugged are not listed.
- Programs are told that something has been plugged in or taken out, up to a second late: all the windows get `WM_DEVICECHANGE`, also with
  the letters of the drives that come and go, and those that ask for a kind of device with `RegisterDeviceNotification` or
  `CM_Register_Notification` get its name. Nobody is asked before something goes, and neither are those told that have asked about
  a handle, nor the services that give their own handle instead of a window.
- What happens to them is in the log `Microsoft-Windows-Kernel-PnP/Configuration`: when one is configured for
  the first time (400), when it starts (410) and when it does not (411). They are noted up to two seconds late.
- The Device Manager does not manage other computers.

**Event log**
- `services.exe` keeps it, in `C:\Windows\System32\winevt\Logs`. The programs use it with `advapi32` or with
  `wevtapi`, which has XPath queries, subscriptions and bookmarks, and there are `wevtutil` and `eventcreate`.
- The files are **not** in the format of Windows (`.evtx`), and those of Windows cannot be opened. `wevtutil epl`
  writes them as XML, and `BackupEventLog`, as `.evt`.
- windrost writes in it when it is turned on and off, what happens to the services, to the tasks and to the
  devices, and when a log is cleared. In the log of security there are the audits of files and keys, and those that services with that
  privilege ask for with `AccessCheckAndAuditAlarm` and the like. There are no logons.
- `eventvwr` shows the logs, filters them, saves them as XML and clears them, and opens those that were saved. It
  shows the last 2000 events of each one. It has no custom views, and does not attach tasks to an event.
- The events of a manifest have no text of their own, and the logs of other computers
  cannot be read.

**Shared folders**
- `lanman.exe` uses the folders of other computers and shares those of this one, with SMB 2 and 3. It is the
  services `LanmanWorkstation` and `LanmanServer`. The folders have a letter, or are named with
  `\\computer\folder`, and programs can be opened from them.
- The other computer is reached by its address, or by a name that the DNS or NetBIOS knows. Computers are not
  found by themselves (WS-Discovery, mDNS), nor does this one announce its name.
- Nothing is sent to another computer without having said which user and password to use.
- To share, `usuario` has to have a password (`net user usuario password`), and it is the only account that can come in from
  another computer. The first shared folder adds a rule to the
  firewall, only for the computers that are near. Whoever
  comes in has the rights of an ordinary program. There are no `C$` or `ADMIN$`, a limit of users, printers, nor a
  list of who is connected.
- When another computer deletes a file, an empty hidden folder, `.smb-deleted`, can stay in the shared one.
- A remembered drive appears as disconnected after a restart, until it is used. It needs the password to have
  been kept with `/savecred`.
- It has been tested against itself and against Samba, never against a real Windows.

**Windows drivers**
- The kernel loads 64-bit `.sys` files: a service of kind `kernel` or `filesys`, with `sc create name type= kernel`,
  `CreateService` or `NtLoadDriver`. Those with `boot`, `system` or `auto` start are loaded when windrost starts,
  before the other services.
- They have some 490 functions of `ntoskrnl.exe`, those that Microsoft documents for a driver that is only software:
  devices and requests, also in layers, cancellation, events and the other waits, timers, DPC, threads, memory, files, the
  registry, texts and exceptions. The programs use them with `CreateFile`, `ReadFile`, `WriteFile` and
  `DeviceIoControl`, also asynchronously.
- Those of a PCI device work if they are made with WDM, with KMDF or, if it is a network card, with NDIS: Plug and
  Play, power, interrupts, registers and DMA. They are installed with their `.inf` (see **Devices**, above). windrost
  keeps its own driver for what it already knows how to use.
- Those of a USB device work too, with WDM or KMDF: they send requests (URB) to the bus, and `usbd.sys` is our own.
  Also with isochronous transfers, which are those of cameras and sound: they always start as soon as possible, and
  only those that come in have been tested. There are no streams of USB 3, nor suspending a device
  (`STATUS_NOT_SUPPORTED`). A driver that only has a function of a device cannot reset it.
  `libusb0.sys` 1.2.6 and `libusbK.sys` 3.0.7 work without changes, tested only with devices made up in QEMU.
- KMDF is our own: `wdfldr.sys`, from the headers that Microsoft publishes, up to version 1.33 and with 352 of its 458
  functions. Missing are the devices that a driver adds below its own by hand (static children), WMI, the class
  extensions (such as those of SPI, GPIO and network cards, `NetAdapterCx`) and interrupts handled in a thread. A driver that
  calls one that is missing gets `STATUS_NOT_SUPPORTED`, and the kernel says which on the console.
- A driver can be that of a bus, with WDM or with KMDF (child lists): the devices that it finds in its own appear
  below it in the Device Manager and come and go while it works. Only those that their bus drives by itself (*raw*
  devices) start: one that needs another driver is shown without it, and none can be installed. They cannot be disabled
  on their own, nor have others below them, and an instance ID that does not fit in 63 characters is refused.
  It has only been tested with KMDF.
- `ndis.sys` is also our own, from the documentation of Microsoft: that of Windows 10 22H2 (6.83), for the drivers of
  network cards (miniports) of NDIS 6. The card gives its network to windrost as one of ours does, with its address,
  its cable and its counters. Only Ethernet cards, and only one card at a time, as with ours: if the kernel already
  has one, that of the driver does not start, and the console says why. With wifi, the cable is used while it is
  connected, and wifi otherwise.
- Missing in NDIS are the drivers of wifi, those of protocols, which register but are never joined to a card, those of
  filters, those made for NDIS 5, receiving in several processors at once (RSS), the virtual functions of a card
  (SR-IOV) and waking the computer. The card does no work for the network, neither sums nor large frames: it is told
  not to. What a driver says about its errors comes out on the console.
- **Many of those that manufacturers give do not work yet**, because they need other parts of Windows: there is no
  wifi, sound (`portcls`), disks (`storport`), HID (`hidclass`), serial ports (`usbser`, `serenum`),
  minifilters (`fltmgr`) or display drivers.
- Interrupts go by line or, if the `.inf` asks for it (`MSISupported`), by message: MSI, and MSI-X with its table,
  also in WDM, KMDF and NDIS. `MessageNumberLimit`, `DevicePolicy` and `AssignmentSetOverride` are heeded. A device
  has up to 64 messages, and all the devices together, 128; if there are not as many left as one can write, it gets a
  single one. A driver is not asked about what it is going to be given (`IRP_MN_FILTER_RESOURCE_REQUIREMENTS`), so it
  cannot choose more messages, nor the processor of each one.
- There is no version 3 of the DMA functions, and a device never goes to sleep. It has been tested in QEMU with
  our own drivers for its `edu` device and its 82576 and RTL8139 network cards, and with five of Red Hat, whose `.sys`
  are unchanged: those of the network (NetKVM), the random numbers, the memory balloon, `pvpanic` and the serial
  ports of virtio (`vioser`), with two ports. The `.inf` of
  NetKVM also installs a program for groups of cards, which was left out. Never with a real device.
- The drivers are never told that memory is short, and those that want to add something to a memory dump
  (`KeRegisterBugCheckReasonCallback`) are not called: none is made.
- If the computer does not survive the start of the driver of a device, it is not started the next time until
  someone enables it or installs it again.
- One that asks for a function that is not there is not loaded, and the kernel says which on the console. So
  antivirus, anti-cheat and virtualization drivers do not load.
- The memory of a program that is given to a driver is copied when the request starts and ends: neither sees what
  the other changes in between. A driver cannot put its memory in a program.
- A driver that is a file system or a disk is loaded, but windrost does not use what is in it. The requests of a file
  system (`FSCTL_*`) do not reach the drivers.
- Neither the signature is checked nor the order of the groups followed. What `DbgPrint` says goes to the
  serial port. The local time of the kernel is UTC.
- **A driver can do anything, and one that fails stops the system**, which says which one it was. If it starts with the
  computer and is not of a device, it will do so each time, and there is no safe mode: only load those that you
  trust.

**Consoles**
- Console windows have no menu of their own and a fixed font size.
