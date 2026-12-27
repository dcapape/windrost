# Normas para trabajar en mi-os

## Registro: se prueba solo en mi-os

No hagas pruebas del registro en el Windows del usuario, ni siquiera con claves temporales en
`HKCU`. Eso incluye las API (`Reg*`, `Nt*Key`), `reg.exe`, `regedit`, los scripts y nuestros
propios programas. Todo se prueba dentro de mi-os, en una máquina virtual.

El 27-12-2026, una prueba que creaba y renombraba claves en `HKCU` coincidió con un pantallazo
azul: falló `CmpKeySecurityIncrementReferenceCount`, del código del registro de Windows.

- Para saber cómo responde Windows, usa la documentación de Microsoft. Si no basta, pregunta al
  usuario.
- `cargo xtask test comparar` ejecuta en Windows los programas de `COMPARED`
  (`xtask/src/main.rs`), y `cargo xtask test`, sin nombres, la incluye. Ahí no puede haber
  ninguno que use el registro. En las ramas donde aún esté `registro.exe`, no lances ninguna
  de las dos.
