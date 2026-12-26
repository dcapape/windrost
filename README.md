# mi-os

Núcleo propio en Rust, inspirado en la arquitectura NT. El objetivo es ejecutar
programas `.exe` de consola sencillos. Se prueba en VirtualBox.

## Uso

```powershell
cargo xtask run                          # arranca la máquina virtual «mi-os» (BIOS)
cargo xtask run --efi                    # lo mismo con firmware UEFI
cargo xtask run C:\ruta\programa.exe a b  # copia ese programa a C:\ y lo ejecuta
cargo xtask test                         # todas las pruebas, en máquinas temporales
cargo xtask test comparar bios-disco     # solo algunas
cargo xtask build                        # solo genera target/mi-os.iso
```

`run` crea la máquina virtual la primera vez. Si ya está encendida, la apaga
antes de arrancar la versión nueva. La salida también queda en `vm/serie.log`.

El disco `C:` es `vm/disco.vhd` (FAT32, 64 MiB) y se conserva entre arranques. El
núcleo le da formato si está en blanco y mantiene al día los archivos del sistema.
Para empezar de cero, borra el archivo con la máquina apagada y quítalo antes de
VirtualBox (Archivo > Herramientas > Medios).

## Qué programas funcionan

Los `.exe` de consola de 64 bits que solo usen `kernel32.dll` y `ntdll.dll`, y
dentro de ellas las funciones ya escritas (unas 140). Si falta una DLL o una
función, el programa no arranca y la pantalla dice cuál es.

Todavía no funcionan los programas compilados de la forma habitual en C, C++ o
Rust: necesitan la biblioteca de C (`msvcrt.dll` o `ucrtbase.dll`). Tampoco hay
hilos, memoria local de hilo (TLS), excepciones estructuradas ni teclado: leer de
la consola devuelve siempre el final de la entrada.

## Preparación en otro equipo

```powershell
winget install Rustlang.Rustup
winget install Oracle.VirtualBox
git clone --depth 1 --branch v11.x-binary https://github.com/limine-bootloader/limine.git third_party/limine
```

Sin las herramientas de C++ de Visual Studio, Rust necesita el entorno GNU:
`rustup set default-host x86_64-pc-windows-gnu`.

## Estructura

- `kernel/`: el núcleo, sin dependencias externas.
  - `arch/`: segmentos, excepciones y temporizador de x86-64.
  - `memory/`: marcos físicos, tablas de páginas y montón.
  - `scheduler.rs`, `stack.rs`, `sync.rs`: hilos, sus pilas y cerrojos.
  - `pe.rs`, `process.rs`: carga de ejecutables y creación de procesos.
  - `syscall.rs`, `object.rs`: llamadas al sistema y sus objetos.
  - `fs/`: disco IDE, FAT32 y archivos abiertos.
  - `tests.rs`: pruebas que se ejecutan dentro del núcleo.
- `comun/`: constantes y estructuras de NT que comparten todos.
- `usuario/`: `ntdll.dll` (llamadas al sistema, cargador de DLL, montón) y
  `kernel32.dll`.
- `programas/`: programas de prueba. `cargo xtask test comparar` los ejecuta en
  Windows y en mi-os, y exige la misma salida y el mismo código.
- `xtask/`: genera la ISO de arranque y maneja VirtualBox.
- `limine.conf`: configuración del arrancador.

## Limitaciones actuales

- Una sola CPU.
- El planificador no hereda prioridades al esperar un `Mutex`.
- El disco se usa sin DMA ni interrupciones, y FAT32 no resiste un corte a media
  escritura.
- No hay zonas horarias, permisos de usuario ni forma de renombrar archivos.
- Se siguen usando las tablas de páginas de Limine y no se recupera su memoria.

## Hitos

- [x] 1. Arrancar y escribir texto en pantalla
- [x] 2. Gestión de memoria, interrupciones y planificador
- [x] 3. Modo usuario y llamadas al sistema
- [x] 4. Cargador de ejecutables PE
- [x] 5. `ntdll` mínimo para un «hola mundo» de Windows
- [x] 6. Sistema de archivos y `kernel32`
- [ ] 7. Ventanas y gráficos

Solo se usa documentación pública: nada de código filtrado ni descompilado de Windows.
