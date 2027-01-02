# Windows commands, certificates and keys: what is done and what is missing

The state of the Windows commands, the certificates and the private keys of windrost, on 31-12-2026.
[User guide](user-guide.md#windows-commands) explains how to use them and
[Compatibility](compatibility.md) what each library does.

- [What is done](#what-is-done)
- [The guardian of the keys](#the-guardian-of-the-keys)
- [What is missing](#what-is-missing)
- [What has been tested](#what-has-been-tested)

## What is done

### Commands

| Area | Commands |
|---|---|
| Files and text | `findstr`, `fc`, `xcopy`, `robocopy`, `attrib`, `tree`, `forfiles`, `format`, `tar`, `certutil`, and `find`, `sort` and `timeout`, the Windows ones only inside `cmd` |
| Network | `ping`, `tracert`, `nslookup`, `netstat`, `arp`, `route`, `curl` |
| System | `setx`, `systeminfo`, `clip`, `choice`, `chcp`, `help`, `rundll32`, `regsvr32` |
| Services, tasks and permissions | `sc`, `net`, `schtasks`, `icacls`, `takeown`, `secedit`, `sfc`, `auditpol`, and the windows `services.msc` and `taskschd.msc` |
| Accounts | `net user`, `net localgroup`, `net accounts`, `runas /user`, `whoami`, and the window `lusrmgr.msc` |
| Devices | `pnputil`, and the window `devmgmt.msc` |
| Event log | `wevtutil`, `eventcreate`, and the window `eventvwr` |
| Shared folders | `net use`, `net share`, `net view`, and `pushd` with `\\computer\folder` |
| Inside `cmd` | `assoc`, `ftype`, `mklink` (`/d`, `/h` and `/j`), and the help of each command with `/?` |

- They are written in Rust, and their messages are in English. What already existed has been used: `find`
  is the one by Microsoft (MIT) and `curl` is [rsurl](https://github.com/KarpelesLab/rsurl) (MIT).
  `tar` and the rest use the crates listed in [COMPONENTS.md](../COMPONENTS.md).
- `route` adds, changes and deletes routes in IPv4 and IPv6, and with `-p` keeps them. `netstat -s` gives
  the real counters of the kernel.
- `sc`, `net start` and `services.msc` manage the services, which `services.exe` runs. It is also the task
  scheduler of `schtasks` and `taskschd.msc`, and has the event log. `sc` also loads
  [Windows drivers](compatibility.md#system-limitations).
- `icacls` and `takeown` change permissions that the kernel enforces.
- `auditpol` chooses what is noted in the log of security. It has `/get`, `/set`, `/list`, `/clear`, `/backup` and
  `/restore`; the policies for each user and the global lists give an error.
  [Compatibility](compatibility.md#system-limitations) has the differences with Windows of all this.
- `tar` reads and makes `.7z`, opens a `.7z` or a `.zip` with a password, and makes a `.zip` with one.

### Code pages

- 38 of them, in the console, in `type`, in `.bat` files and in `MultiByteToWideChar` and the like,
  including those of three and four bytes (54936, 51932) and UTF-7 (65000).

### Certificates

- The stores are in the registry, as in Windows, for the user and for the computer. Mozilla's roots are
  always in `Root`.
- `certutil` shows and checks certificates, changes the stores, and imports and exports `.pfx` files.
- Chains are checked with signature, dates, usage, name and constraints, and whether something has been
  revoked is looked up in its CRL. Programs that are signed are checked too.
- Certificates can be made: `CertCreateSelfSignCertificate`, `CryptSignAndEncodeCertificate`, requests
  (PKCS #10) and lists of revoked ones.

### Messages

- `CryptSignMessage`, `CryptEncryptMessage` and the like, with their checks and their decryption, and the
  same step by step with `CryptMsgOpenToEncode` and `CryptMsgOpenToDecode`.
- They are signed with RSA (PKCS #1) and with elliptic curves, and encrypted for RSA (PKCS #1 and OAEP)
  and for elliptic curves, with AES or 3DES. RC2 is only opened.

### Keys

- RSA, and the P-256, P-384 and P-521 curves, for the user or for the computer.
- [The guardian](#the-guardian-of-the-keys) keeps them, and asks before another program uses them.

## The guardian of the keys

The programs do not have the private keys that are kept. `keeper.exe` has them, and it is asked to sign,
decrypt or agree on a key. It also knows which authorities the user has decided to trust.

| Piece | Where |
|---|---|
| Opening it when it is needed, above all the other programs | `kernel/src/process.rs` (`start_service`) |
| Its pipe, which only the system can create | `kernel/src/pipe/named.rs` |
| Its folder, `C:\Windows\Keeper`, and its own files, which nobody else can change | `kernel/src/security.rs` |
| Its windows, above the others and out of reach of the other programs | `kernel/src/window.rs`, `kernel/src/syscall/window.rs` |
| The program | `usuario/utiles/src/keeper.rs` |
| Who can do what, and the questions | `usuario/crypt32/src/bcrypt/guard.rs` |
| What it keeps | `usuario/crypt32/src/bcrypt/saved.rs` |
| What the programs say to it | `usuario/crypt32/src/bcrypt/keeper.rs` |

- The program that made or imported a key uses it without asking. When another one wants to, there is a
  question: always, until that program is closed, or no. A program that is told no does not ask again
  until it is closed.
- Taking a private key out is always asked, also to the program that made it. So is deleting or replacing
  one of another program.
- Every use is asked about if the key was made that way: `NCRYPT_UI_PROTECT_KEY_FLAG` or
  `CRYPT_USER_PROTECTED`.
- Adding an authority to `Root`, or deleting it, is asked both for the user and for the computer. One that
  is written in the registry without asking is not trusted.
- The question only accepts the keyboard and the mouse of the computer. While it is on the screen, no
  program can simulate keys, move the pointer, cover it, put anything inside it, send it messages, take the
  keyboard or the mouse away from it, or see what is typed. No other window can be activated until it is
  answered. The answers other than no wait for one second, so that nobody accepts it while typing
  something else.
- With `NCRYPT_SILENT_FLAG` there is no question, and the function fails with `NTE_SILENT_CONTEXT`.

### Coming from an earlier version

- The keys that were already kept go to the guardian the first time that a program uses `ncrypt`. They
  belong to no program, so the first use of each one is asked about.
- **The authorities that were in `Root` have to be added again**: the user was not always asked about
  them.

### What it does not protect from

- A program is known by where its file is. Whoever can replace that file, or change the memory of the
  program while it is open, can use its keys. Any program can do the second to those that have the same
  rights. Replacing those of the system, and touching those of an administrator, takes
  [the rights of one](user-guide.md#user-account-control).
- `cmd`, `python` and the like are one program each, whoever tells them what to do. What is allowed to
  one of them is allowed to all that it runs. `certutil` is one of the commands of `utiles.exe`, and that
  is the name in the question.
- The disk is not encrypted. Whoever takes it, or starts the computer with something else, can read
  what the guardian keeps.
- Nobody has audited it.

## What is missing

### Commands

- PowerShell, `wmic`, `chkdsk`, `diskpart`, `dism` and `bcdedit`.
- Of `net`, printers and who is connected (`net session`, `net file`). `net accounts` shows the rules of the passwords, but
  does not change them, and `net user` has no expiration, hours or computers.
- `driverquery`.
- Managing another computer with `sc`, `schtasks`, `takeown`,
  `services.msc`, `taskschd.msc` or `lusrmgr.msc`.
- `mmc.exe` only has the consoles of the services, the scheduled tasks, the events, the accounts and the devices, and cannot make others.
- `certreq`, and asking an authority for a certificate.

### Certificates

- OCSP. Of the certificates that only offer that, it is not known whether they have been revoked.
- TLS with servers whose certificate has a P-521 key (`secur32`). Everywhere else they are accepted.
- `CertSelectCertificateChains`, and the windows of `cryptui` that show or choose certificates.
- Finding which catalog a file is signed in (`CryptCATAdminEnumCatalogFromHash`), and RSA-PSS signatures.
- The browsers and `curl` use their own roots. That is on purpose.

### Messages

- Dates signed by others (`CryptRetrieveTimeStamp`) and countersignatures.
- Signing with RSA-PSS, and encrypting with AES-GCM.
- `CryptSignMessageWithKey`, adding or removing signers of a message that is already made, and signing
  lists of trust (CTL).
- Messages that are given to the program as they are made (`CMSG_STREAM_INFO`): the function fails.

### Keys

- Other curves, such as Ed25519 and Brainpool, a TPM and smart cards.
- A password for each key: `NCRYPT_UI_FORCE_HIGH_PROTECTION_FLAG` fails.
- A window to see which programs can use each key, and to take back an "always". For now, the key has to be
  exported, deleted and imported again.
- The functions of the older `CryptAcquireContext` do not see these keys.

## What has been tested

- `event-log`, `old-tasks`, `session`, `object-permissions`, `network-folders`, `drivers`, `services`,
  `services-window`, `tasks` and `permissions`, and those that restart the machine in between,
  `services-restart`, `tasks-restart`, `permissions-restart` and `drivers-restart`, are scenarios too.
- `windows-commands`, `saved-keys`, `signed-messages` and `system-dlls` are scenarios of
  [`cargo xtask test`](development.md#tests). The questions are answered from outside, with the keyboard
  of the machine, because the programs cannot.
- OpenSSL has checked and opened the messages, certificates and requests made by windrost, and windrost those
  made by OpenSSL.
- All of this has been tested on QEMU. **It has not been run on VirtualBox yet**, nor compared with a real
  Windows. Those tests write in the registry and in the stores, so they never run on Windows.
- Of `gestor`, which shares the `.7z` library with `tar`, it has only been checked that it compiles.
