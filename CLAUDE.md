# Rules for working on mi-os

## Registry: test only inside mi-os

Do not test the registry on the user's Windows, not even with temporary keys in
`HKCU`. That includes the APIs (`Reg*`, `Nt*Key`), `reg.exe`, `regedit`, scripts and our
own programs. Everything is tested inside mi-os, in a virtual machine.

On 27-12-2026, a test that created and renamed keys in `HKCU` coincided with a blue
screen: `CmpKeySecurityIncrementReferenceCount`, from the Windows registry code, failed.

- To find out how Windows responds, use Microsoft's documentation. If that is not enough, ask the
  user.
- `cargo xtask test compare` runs the programs in `COMPARED` on Windows
  (`xtask/src/main.rs`), and `cargo xtask test`, with no names, includes it. There must be
  none there that uses the registry. On branches where `registro.exe` is still present, run neither
  of the two.
