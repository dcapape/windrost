| File | What it is |
|---|---|
| `mi-os-memory.iso` | To try mi-os without preparing anything. `C:` is in memory: **everything is lost when you turn it off**, and it does not touch any disk |
| `mi-os.iso` | Keeps what you do on a disk, which has to be made with `cargo xtask disk`. **Not for a real computer**: it looks for disks |
| `SHA256SUMS` | To check the downloads |

In VirtualBox, make a machine of type "Other/Unknown (64-bit)" with 4 GB of memory and without a disk, and put
`mi-os-memory.iso` in its optical drive.

These files are made by GitHub Actions, which has started them in QEMU before publishing them. The
time zone at the start is UTC, and the names of countries, languages and time zones are in English.

mi-os is experimental: do not use it with sensitive data. See the
[current limitations](https://github.com/dcapape/windrost#current-limitations), the
[user guide](https://github.com/dcapape/windrost/blob/main/docs/user-guide.md) and the licenses of
[what it includes](https://github.com/dcapape/windrost/blob/main/COMPONENTS.md).
