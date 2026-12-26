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
cargo xtask gestor instalar ripgrep      # arranca mi-os y ejecuta en ella el gestor
cargo xtask componentes                  # inventario de lo ajeno (ver más abajo)
```

`run` crea la máquina virtual la primera vez. Si ya está encendida, la apaga
antes de arrancar la versión nueva. La salida también queda en `vm/serie.log`.
En una copia de trabajo de git (`git worktree`) la máquina se llama `mi-os-<carpeta>`,
para no tocar la de la copia principal.

El disco `C:` es `vm/disco.vhd` (FAT32, 64 MiB) y se conserva entre arranques. El
núcleo le da formato si está en blanco y mantiene al día los archivos del sistema.
Para empezar de cero, borra el archivo con la máquina apagada y quítalo antes de
VirtualBox (Archivo > Herramientas > Medios).

## Qué programas funcionan

Los `.exe` de consola de 64 bits que solo usen `kernel32.dll`, `ntdll.dll` y `ws2_32.dll`, y
dentro de ellas las funciones ya escritas (unas 140). Si falta una DLL o una
función, el programa no arranca y la pantalla dice cuál es.

Todavía no funcionan los programas compilados de la forma habitual en C, C++ o
Rust: necesitan la biblioteca de C (`msvcrt.dll` o `ucrtbase.dll`). Tampoco hay
hilos, memoria local de hilo (TLS), excepciones estructuradas ni teclado: leer de
la consola devuelve siempre el final de la entrada.

## Gestor de aplicaciones

`gestor.exe` va incluido en mi-os. Baja apps de sus repositorios oficiales en GitHub y
las instala en `C:\Apps`:

```
gestor lista [texto]        apps del catálogo
gestor info <app>           origen, licencia y última versión
gestor instalar <app>...    la última versión; con app@versión, esa
gestor ejecutar <app> ...   la ejecuta, y la instala antes si hace falta
gestor novedades            qué apps instaladas tienen una versión nueva
gestor actualizar [app]...  las pone al día
gestor quitar <app>...      las borra
gestor revisar <app>        qué le falta a mi-os para ejecutarla
```

Mientras mi-os no tenga teclado, se usa con `cargo xtask gestor <orden>`.

- Solo instala lo que está en `usuario/gestor/catalogo.txt`. Para añadir una app basta
  con una línea.
- Solo habla por HTTPS con servidores de GitHub, y comprueba el certificado y el
  SHA-256 que publica GitHub. Si un archivo antiguo no lo tiene, avisa.
- **Instalar no es ejecutar**: casi todas piden todavía DLL o funciones que mi-os no
  tiene. Al instalarlas, el gestor dice cuáles.
- GitHub admite 60 consultas por hora sin cuenta, y cada instalación gasta una.
  `novedades` no gasta ninguna.

También funciona en Windows, con la variable `GESTOR_CARPETA` para elegir dónde
instala.

## Componentes ajenos

[COMPONENTES.md](COMPONENTES.md) lista todo lo que no es de mi-os: versión, licencia,
origen y para qué está. Se genera a partir de `componentes.txt`, `Cargo.toml`,
`Cargo.lock` y el catálogo del gestor, y las pruebas fallan si no está al día.

```powershell
cargo xtask componentes novedades             # qué tiene una versión nueva
cargo xtask componentes actualizar rustls     # la cambia y pasa todas las pruebas
cargo xtask componentes actualizar            # todas las que no rompen compatibilidad
```

Si alguna prueba falla, `actualizar` deja los archivos como estaban. Las versiones son
exactas: nada cambia sin pedirlo. Para usar una biblioteca nueva hay que fijarla en
`Cargo.toml` y decir en `componentes.txt` para qué está. Rust se actualiza aparte, con
`rustup update stable`.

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
  - `net/`: tarjeta Intel e1000, IPv4, UDP, TCP y DHCP.
  - `tests.rs`: pruebas que se ejecutan dentro del núcleo.
- `comun/`: constantes y estructuras de NT que comparten todos.
- `usuario/`: `ntdll.dll` (llamadas al sistema, cargador de DLL, montón),
  `kernel32.dll`, `ws2_32.dll` (sockets y DNS) y `gestor.exe`.
- `programas/`: programas de prueba. `cargo xtask test comparar` los ejecuta en
  Windows y en mi-os, y exige la misma salida y el mismo código.
- `xtask/`: genera la ISO de arranque y maneja VirtualBox.
- `limine.conf`: configuración del arrancador.

## Limitaciones actuales

- Una sola CPU.
- El planificador no hereda prioridades al esperar un `Mutex`.
- La red solo admite IPv4 y conexiones salientes: `listen` y `accept` fallan. La
  tarjeta se consulta cien veces por segundo, sin interrupciones.
- El gestor necesita una CPU con `RDRAND`; sin ella no puede cifrar y se niega.
- Las pruebas `red` y `gestor` necesitan Internet.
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
