# mi-os

Núcleo propio en Rust, inspirado en la arquitectura NT. El objetivo es ejecutar
programas `.exe` sencillos, de consola y con ventanas. Se prueba en VirtualBox.

## Uso

```powershell
cargo xtask run                          # arranca la máquina virtual «mi-os» (BIOS)
cargo xtask run --efi                    # lo mismo con firmware UEFI
cargo xtask run C:\ruta\programa.exe a b  # copia ese programa a C:\Pruebas y lo ejecuta
cargo xtask test                         # todas las pruebas, en máquinas temporales
cargo xtask test comparar bios-disco     # solo algunas
cargo xtask test --cpu 2 bios-esfuerzo   # con ese número de procesadores
cargo xtask medir                        # mide el disco, el cálculo y la apertura de programas
cargo xtask build                        # solo genera target/mi-os.iso
cargo xtask gestor instalar ripgrep      # arranca mi-os y ejecuta en ella el gestor
cargo xtask componentes                  # inventario de lo ajeno (ver más abajo)
```

`run` crea la máquina virtual la primera vez. Si ya está encendida, la apaga
antes de arrancar la versión nueva. La salida también queda en `vm/serie.log`.
Si no se le da un programa, mi-os abre al encender el escritorio (ver más abajo), y lo vuelve
a abrir si se cierra. Si falla nada más abrirse, abre `brush` en la pantalla entera; para eso
hay que instalarlo antes, con `cargo xtask gestor instalar brush`.
Para apagar desde dentro está `shutdown /s`, y `shutdown /r` reinicia (ver más abajo).
En una copia de trabajo de git (`git worktree`) la máquina se llama `mi-os-<carpeta>`,
para no tocar la de la copia principal.

La máquina tiene cuatro procesadores, y mi-os reparte los hilos entre ellos. `--cpu`
cambia cuántos, detrás de `run`, `test`, `medir` o `apps`: `cargo xtask run --cpu 1`. En
las pruebas, las máquinas con UEFI llevan uno solo, para probar siempre las dos cosas. Las
de `esfuerzo` ponen a trabajar a la vez muchos hilos y programas.

El disco `C:` es `vm/disco.vhd` (FAT32, 4 GiB) y se conserva entre arranques. El
núcleo le da formato si está en blanco y mantiene al día los archivos del sistema.
Si el que tienes es más pequeño, de versiones anteriores, `run` pasa todo lo que hay en él a
uno de 4 GiB y conserva el otro con su tamaño en el nombre, como `vm/disco-1024.vhd`. Cuando
veas que todo está bien, lo puedes borrar.
Para empezar de cero, borra el archivo con la máquina apagada y quítalo antes de
VirtualBox (Archivo > Herramientas > Medios).

Dentro de `C:` cada cosa tiene su carpeta:

| Carpeta | Qué hay |
|---|---|
| `C:\Windows` | el sistema: las DLL y `gestor.exe` en `System32`, y las letras en `Fonts` |
| `C:\Apps` | las apps del gestor, y en `bin` sus órdenes |
| `C:\Users\usuario` | lo del usuario: `AppData`, `Documents`… |
| `C:\Temp` | archivos temporales. mi-os no la vacía |
| `C:\Pruebas` | los programas de prueba, y los que se ejecutan con `cargo xtask run` |

`System32`, `Apps\bin` y `Pruebas` están en el `PATH`. En las primeras versiones, los
programas de prueba y el gestor estaban en la raíz: el núcleo los borra de ahí la primera
vez que arranca con un disco de entonces.

### Si se corta la corriente

El disco no se estropea. mi-os junta los cambios y los guarda de una vez cada segundo:
primero los apunta en un **diario** y después los lleva a su sitio. Si se corta a medias,
al encender termina lo que estaba apuntado o se queda como antes. En la práctica:

- Se puede perder lo del último segundo, salvo lo que un programa haya pedido asegurar con
  `FlushFileBuffers`.
- Un archivo que sustituye a otro, que es como guardan muchos programas, queda entero: el de
  antes o el nuevo.
- Si un programa cambia un archivo sin sustituirlo, puede quedar parte de lo viejo y parte
  de lo nuevo. En Windows pasa lo mismo.

El diario va en el hueco que hay delante de la partición, así que el disco sigue siendo un
FAT32 corriente. En uno que no haya preparado mi-os no se usa. Para que también valga si se
va la luz en este equipo, `cargo xtask` configura VirtualBox para que no deje en la caché de
Windows lo que mi-os pide asegurar.

`cargo xtask test cortes` lo comprueba: simula miles de cortes con el mismo código del
núcleo, y después apaga de golpe varias veces una máquina que está escribiendo.

## Apagar y reiniciar

Desde brush o cualquier programa:

| Orden | Qué hace |
|---|---|
| `shutdown /s`, `halt` o `poweroff` | apaga |
| `shutdown /r` o `reboot` | reinicia |
| `shutdown /s /t 60` | apaga dentro de 60 segundos; Ctrl+C lo cancela |

Sin `/t` es inmediato. Antes se termina la escritura en curso, se borran los archivos
temporales y se vacía la caché del disco. **Los programas abiertos no reciben ningún
aviso**: lo que no se haya guardado en ellos se pierde.

Los programas pueden pedirlo con `ExitWindowsEx`. El núcleo sigue lo que dicen las tablas
ACPI del equipo; solo se ha probado en VirtualBox, con BIOS y con UEFI.

## Zona horaria

Al principio es la del Windows en el que se prepara mi-os. Para cambiarla, desde brush o
cualquier programa:

| Orden | Qué hace |
|---|---|
| `tzutil /g` | dice cuál hay |
| `tzutil /l argentina` | busca en la lista; sin texto, salen todas |
| `tzutil /s Madrid` | elige una, por una ciudad de su descripción o por su nombre entero |

Los programas abiertos lo notan en el acto, salvo los que usan la hora de la biblioteca de C,
que en Windows tampoco se enteran hasta que se vuelven a abrir. Se conserva entre arranques:
está en el registro, donde la guarda Windows. El horario de verano cambia solo, y las fechas
antiguas usan las reglas de su año.

La lista sale del Windows en el que se compila mi-os, que la recibe con sus
actualizaciones, y no está en este repositorio. Por dentro el reloj va siempre en hora
universal, y también las fechas de los archivos: si se abre el disco desde Windows, que las
espera en hora local, salen con esa diferencia.

## Órdenes con su nombre de Windows

Vienen con mi-os, sin instalar nada, y las encuentra cualquier programa desde cualquier
carpeta. Admiten las opciones de Windows más usadas y terminan con sus mismos códigos:

| Orden | Qué hace |
|---|---|
| `cls`, `clear`, `limpiar` | borra la pantalla |
| `dir` | lista una carpeta: `/b`, `/s`, `/w`, `/a`, `/o`… |
| `copy`, `move`, `ren` (o `rename`) | copia, mueve y cambia de nombre; `/y` no pregunta |
| `del` (o `erase`) | borra archivos: `/s`, `/q`, `/f`, `/p` |
| `md`, `rd` | crea y borra carpetas; `rd /s /q` borra lo que tengan |
| `type`, `where`, `ver` | enseña un archivo, busca un programa y dice la versión |
| `tasklist`, `taskkill` | lista y cierra procesos: `/fo`, `/fi`, `/im`, `/pid`, `/t` |
| `reg` | consulta y cambia el registro: `query`, `add`, `delete`, `copy`, `compare`, `export`, `import` |
| `autoria` | dice quién creó y quién cambió algo del registro; no es de Windows (ver [Registro](#registro)) |
| `winget` | instala programas del catálogo de Windows, con [Pinget](https://github.com/Devolutions/pinget) (ver más abajo) |
| `notepad` | abre el bloc de notas, `notepad0`, que viene con mi-os |
| `taskmgr` | abre el administrador de tareas, `taskman`, que viene con mi-os |

Dentro de brush hay que tener en cuenta que:

- La barra `\` se escribe doble o entre comillas; también vale `/`: `dir C:/Windows`.
- `type` es una orden suya, que dice qué es otra orden. Para ver un archivo, `cat`.
- `dir` es la de Windows, no la de coreutils.

Tampoco hay `ipconfig`, `ping`, `findstr` ni `xcopy`. `sort`, `mkdir` o `more` son las de
Unix, y `find` se instala con `findutils`.

## `cmd.exe`

Muchos programas de Windows lanzan órdenes con `cmd /c …`, y mi-os trae el suyo, hecho desde
cero. Entiende `&`, `&&`, `||`, `|`, las redirecciones, los paréntesis, `if`, `for` (también
`/d`, `/r`, `/l` y `/f`), `set /a`, `set /p`, `%VARIABLE:~2,3%`, `%~nxi` y, con `/v:on`,
`!VARIABLE!`. Con `cmd` a secas o `cmd /k` se puede escribir en él, aunque la línea de
órdenes de mi-os sigue siendo brush.

También ejecuta archivos `.bat` y `.cmd`, desde él o desde brush: `%1` y `%~dp0`, etiquetas
con `goto` y `call`, `shift`, `exit /b`, `setlocal`, también con
`enabledelayedexpansion`… Se leen a la vez que se ejecutan, como en Windows. Si se guardan
con acentos, mejor en UTF-8. Ctrl+C los para; si se han abierto desde el propio `cmd`,
preguntando antes.

Dos pruebas le dan más de setecientas líneas y casi doscientos archivos `.bat` a este y al
de Windows, y exigen el mismo resultado. Lo que falta:

- No tiene `assoc`, `ftype` ni `mklink`, ni las ayudas con `/?`.
- `date` y `time` enseñan la fecha y la hora, pero no las cambian.
- `copy uno+dos tres` no añade al final el carácter 26, como hace Windows sin `/b`.

## Órdenes de Unix

`ls`, `cp`, `cat`, `rm`, `sort` y las demás de coreutils también vienen con mi-os. Son las
de [uutils](https://github.com/uutils/coreutils), hechas en Rust: un solo programa,
`C:\Windows\System32\coreutils.exe`, con un acceso por cada orden en `C:\Windows\Unix`. Esa
carpeta va en el `PATH` detrás de las del gestor, así que si instalas otra versión con
`gestor instalar coreutils` se usa la tuya, y al quitarla vuelve la de mi-os.

Lo mismo pasa con el bloc de notas, [notepad0](https://github.com/claudehenchoz/notepad0).
Está en `C:\Windows\Notepad0`, con su licencia, y se abre con `notepad`. Y con el
administrador de tareas, [taskman](https://github.com/aufkrawall/taskman), que está en
`C:\Windows\Taskman` y se abre con `taskmgr` o desde la barra del escritorio: enseña los
procesos, los cierra, los para y dibuja lo que se usa del procesador, la memoria, el disco y
la red. No ve la tarjeta gráfica, ni cuánto usa cada programa el disco o la red, y su lista
de servicios sale vacía, porque mi-os no tiene.

## Qué programas funcionan

Los `.exe` de 64 bits cuyas funciones estén en las DLL de mi-os: `ntdll.dll`,
`kernel32.dll`, `msvcrt.dll`, `combase.dll`, `oleaut32.dll`, `shell32.dll`,
`secur32.dll`, `crypt32.dll`, `ws2_32.dll`, `iphlpapi.dll`, `user32.dll`, `gdi32.dll`,
`msimg32.dll`, `comctl32.dll`, `comdlg32.dll`, `msftedit.dll`, `version.dll`, `imm32.dll`,
`dwmapi.dll`, `uxtheme.dll`, `dwrite.dll`, `gdiplus.dll`, `winmm.dll` y las que estas
sustituyen, como `ole32.dll`, `shlwapi.dll`, `advapi32.dll`, `wininet.dll`, `propsys.dll`,
`ucrtbase.dll` o `VCRUNTIME140.dll`.
Entre ellos están los programas corrientes de Rust, los de C++ con excepciones y 47 de
las 51 apps probadas del gestor (ver más abajo). Si falta una función, la pantalla dice cuál
es cuando el programa intenta usarla.

Las DLL tienen lo que piden las apps, no todo lo de Windows, y algunas partes contestan que
no hay: `combase.dll` solo crea los objetos COM de las DLL de mi-os y las clases que registra
el propio programa, y `shell32.dll` no conoce tipos de archivo. Otras contestan como un
Windows sin esa parte, para que el programa siga sin ella:

- `imm32.dll`: no hay editor de entrada para escribir en chino, japonés o coreano.
- `dwmapi.dll`: no hay composición de escritorio, así que tampoco marcos transparentes ni
  título oscuro. Los límites de una ventana sí los da.
- `uxtheme.dll`: no hay temas ni animaciones, y el programa dibuja al modo clásico.
- `winmm.dll`: no hay tarjeta de sonido. La hora y los avisos periódicos sí funcionan, con
  una precisión de 10 milisegundos: si se pide más, contesta que no puede. También hace de
  `mfplat.dll`, y contesta como un Windows N, que no puede poner vídeos.
- `advapi32.dll`: no hay dónde guardar contraseñas (`CredWriteW` falla), ni servicios, ni
  registro de sucesos (`RegisterEventSourceW` falla). Los sucesos de ETW se aceptan, pero
  nadie los escucha. Las listas de permisos se pueden hacer y leer, aunque mi-os no las
  aplica. El cifrado antiguo (`Crypt*`) hace resúmenes y números aleatorios, pero no tiene
  claves. Cargar una parte del registro de un archivo (`RegLoadKeyW`), guardarla en uno y
  apagar el equipo (`InitiateShutdownW`) fallan por falta de permiso. `CreateRestrictedToken`
  **falla siempre**: aquí no se puede encerrar a un programa, y decir que sí sería engañarlo.

`shell32.dll` copia, mueve, renombra y borra con `SHFileOperationW` e `IFileOperation`, y
pregunta antes de reemplazar o borrar si el programa no pide lo contrario. **No hay papelera**:
lo que un programa borra así se pierde aunque pida poder deshacerlo. Tampoco hay zona de
avisos, y `Shell_NotifyIconW` falla. Las carpetas como objeto (`IShellFolder`), los avisos de
cambios (`SHChangeNotifyRegister`) y la lista de programas con que abrir algo tampoco están.

`SHObjectProperties`, y `ShellExecuteExW` con `properties`, enseñan las propiedades de un
archivo, una carpeta o un disco, y cambian si es de solo lectura o está oculto.

Los accesos directos (`.lnk`) se crean y se leen con `IShellLinkW`, y se abren con
`ShellExecute`, desde la consola, el escritorio o arke. Los de Windows valen en mi-os, y los de
mi-os, en Windows.

`dwrite.dll` mide, coloca y dibuja las letras de los programas modernos (DirectWrite), con las
mismas medidas que Windows con las mismas fuentes; los bordes cambian un poco. No tiene letras
de colores, ligaduras, texto de derecha a izquierda, subrayados ni partir líneas por el ancho.

`gdiplus.dll` (GDI+) dibuja figuras, textos e imágenes, y abre PNG, JPEG, GIF, BMP y TIFF. Tiene
las funciones que usa SumatraPDF. Guarda solo en PNG y BMP, y no abre iconos ni metarchivos (WMF
y EMF).

Un objeto COM se puede pasar a otro hilo del mismo programa, que lo llama directamente, pero
no a otro programa.

`comctl32.dll` tiene la lista (`SysListView32`) con su cabecera, el árbol, las pestañas, las
barras de herramientas, de estado, de progreso y de bandas, el deslizador, las flechas de
subir y bajar, los avisos emergentes, los enlaces, las listas de imágenes y las subclases.
Son los de la versión 6 aunque el programa no lleve manifiesto, con el aspecto plano de
Windows 10. También tiene las hojas de propiedades y los asistentes. Los cuadros de tareas
(`TaskDialogIndirect`) enseñan siempre los detalles y no tienen barra de progreso.

`comdlg32.dll` tiene los cuadros de abrir y guardar, color, letra, buscar y reemplazar. Los de
abrir y guardar sirven para `GetOpenFileName` y para la forma nueva, por COM (`IFileDialog`),
que también elige carpetas; en las dos, los programas pueden añadir sus controles.
`SHBrowseForFolderW` abre el mismo cuadro, sin hacer caso de la carpeta raíz ni de la función
de aviso. Los de imprimir contestan que no hay impresoras. También está aquí el de «Abrir con»,
que en Windows es otro programa.

`msftedit.dll` tiene el cuadro de texto con formato, `RICHEDIT50W`: letras, colores,
párrafos, listas, tabuladores, enlaces, deshacer por pasos, zoom, buscar y RTF, que lee,
guarda y pasa por el portapapeles. Lo que falta:

- No guarda imágenes ni objetos, y las tablas quedan como texto separado por tabuladores.
- No tiene el modelo de objetos de texto (`ITextDocument`), ni el control sin ventana de
  `CreateTextServices`.
- No se puede arrastrar el texto elegido a otro sitio.
- Las clases antiguas, `RichEdit20W` y `RichEdit20A`, eran de `riched20.dll`, que no está.

`ole32.dll` tiene el portapapeles y arrastrar y soltar, pero solo se arrastra entre
ventanas de un mismo hilo; las de otros programas no aceptan nada. También tiene los flujos
en memoria (`CreateStreamOnHGlobal`), los nombres de objetos (`IMoniker`) y los textos de
WinRT (`HSTRING`), pero ninguna de las clases de WinRT. La lista de objetos en marcha es de cada programa: no se ven los de otros.
No abre documentos compuestos (`StgOpenStorage`), como los `.doc` antiguos, ni incrusta
objetos de otros programas.

`oleaut32.dll` tiene los `VARIANT` y sus conversiones, las listas (`SAFEARRAY`), las fechas y
los errores de COM, y hace cuentas con `VARIANT` como las de Visual Basic (`VarAdd`,
`VarCat`…). Los números y las fechas se leen y se escriben siempre como en Estados Unidos. No hay bibliotecas de tipos (`LoadTypeLib` falla). También hace de `propsys.dll`, con
los `PROPVARIANT` y sus conversiones, pero sin la descripción de cada propiedad.

`crypt32.dll` comprueba los certificados de los servidores con las raíces de Mozilla:
firmas, fechas, uso y nombre. No sabe si se han revocado, y lo dice a quien lo pregunta.
Tampoco puede enseñar la lista de raíces: el almacén `ROOT` no se abre. Lee y escribe los
certificados, sus nombres y sus extensiones, y cifra para el usuario con `CryptProtectData`,
con una clave guardada en su carpeta: protege de quien se lleve solo el archivo cifrado, no de
otro programa de mi-os. No hay dónde guardar claves privadas, así que los `.pfx` no se
importan. `bcrypt.dll`, que también es esta, tiene resúmenes, AES, RSA y curvas.

También lee la firma de los programas y hace de `wintrust.dll`. `WinVerifyTrust` distingue
un programa sin firma, uno cambiado después de firmarlo y uno intacto, pero **nunca da una
firma por buena**: mi-os no tiene las raíces de quienes certifican a los fabricantes de
programas, y contesta que no confía en la suya.

`secur32.dll` cifra las conexiones con TLS (Schannel) para los programas que no traen su
propia biblioteca. Los demás protocolos, como Kerberos o NTLM, no están.

`wininet.dll` descarga por HTTP y HTTPS, sin caché, cookies guardadas ni FTP. `dbghelp.dll`
recorre la pila, pero solo sabe los nombres de las funciones que exporta cada DLL: no lee
archivos de símbolos. No hay impresoras: las listas de `winspool.drv` salen vacías y
`StartDoc` siempre falla.

De `d2d1.dll` (Direct2D) solo están las cuentas con matrices y colores: crearlo falla, y el
programa tiene que dibujar de otra manera.

Los átomos globales (`GlobalAddAtomW`) solo los ve el programa que los crea, y no hay DDE.
Lo de las tiendas y versiones nuevas de Windows, como los paquetes, las novedades por encender
o los dispositivos hechos por programas, contesta que no está.

`SHBrowseForFolderW` abre el cuadro moderno, sin hacer caso de la carpeta raíz ni de la función
de aviso.

## Registro

Los programas pueden leer y escribir en `HKEY_LOCAL_MACHINE`, `HKEY_CURRENT_USER`,
`HKEY_CLASSES_ROOT` y `HKEY_USERS`. Lo que escribe uno lo ven los demás en el acto, y se
conserva entre arranques. Al principio está vacío, salvo las claves `Software` y
`Software\Classes`, que los programas dan por hechas, la zona horaria y una entrada que
dice a `winget` que el paquete de Visual C++ ya está.

Se guarda en `C:\Windows\System32\config`, en `registro.0` o `registro.1`: es un diario, y
si una escritura se corta a medias solo se pierde ese cambio. Si se va la corriente se puede
perder el último segundo, salvo lo asegurado con `RegFlushKey`. Para vaciarlo, borra esos
archivos sin ningún programa abierto. `usuario/kernel32/src/registry/store.rs` explica el
formato.

De cada clave y de cada valor se guarda cuándo se creó y cuándo se cambió por última vez, y con
qué programa y qué usuario. Windows solo tiene la fecha del último cambio de las claves.

`regedit` abre el editor del registro, propio, con el árbol de claves a la izquierda y los
valores a la derecha, como el de Windows. Además tiene columnas con quién cambió y quién creó
cada valor y cuándo, por las que se puede ordenar, y abajo lo dice entero del valor o la clave
que se elija. «Buscar» también mira en esos programas y usuarios. `regedit /s archivo.reg`
importa sin preguntar, y `regedit /e archivo.reg [clave]` exporta. Los archivos `.reg` son los
de Windows, en los dos sentidos, y se abren con él. Un `.reg` no lleva la autoría: lo que se
importa pasa a ser de quien lo importa. Al cambiar de nombre una clave se conserva quién la
creó; al cambiárselo a un valor, que Windows no sabe hacer sin copiarlo, empieza de nuevo.

Desde brush se puede ver con una orden propia:

| Orden | Qué enseña |
|---|---|
| `autoria HKCU/Software/Arke` | una clave y sus valores; con `/s`, también las de dentro |
| `autoria HKCU/Software/Arke /v Ancho` | un solo valor; con `/ve`, el predeterminado |

- Escribir lo que ya había no cuenta como un cambio. No hay historial, y lo que se borra se
  lleva sus datos.
- El programa es el `.exe` del proceso: lo que haga una DLL sale con el programa que la usa.
- Lo apunta cada programa al escribir. Sirve para orientarse, no como prueba contra uno que
  mienta.
- De lo escrito con un mi-os anterior solo se sabe la fecha del último cambio de las claves. Al
  revés no se puede: un mi-os anterior no entiende este registro, y empezaría otro vacío.

No hay permisos por clave, enlaces entre claves, `HKEY_CURRENT_CONFIG` ni datos de
rendimiento. La vista de 32 bits de `HKLM\Software` está aparte, en `WOW6432Node`, pero
`Classes` es la misma entera en las dos.

## Escritorio

Es [RustShell](https://github.com/Alttrest/RustShell), hecho en Rust: una barra de tareas, un
menú Inicio con buscador, iconos en el escritorio y Alt+Tab con las ventanas a la vista. Está
en `C:\Windows\RustShell`, con su licencia. No se usa el programa que publica su autor: se
compila aquí desde [una copia](https://github.com/dcapape/RustShell), en su rama `mi-os`, que
usa los programas de mi-os y no pregunta a Internet sin pedirlo.

- La **tecla Windows** abre el menú Inicio. En él salen los accesos directos y los programas
  con ventanas que se instalen con el gestor.
- Está en español, y en sus ajustes se puede poner en inglés o en turco. Los textos están en
  `src/es.rs` y `src/en.rs` de la copia.
- Sus ajustes están en `C:\Users\usuario\AppData\Local\RustShell`. Si un mi-os anterior los
  dejó en `C:\RustShell`, al abrirse los lleva allí.
- «Terminal» abre `brush` si está instalado, y si no, `cmd`.
- Vienen anclados Archivos, Terminal, el bloc de notas, Rustyard y el editor del registro.
- El explorador de archivos es arke, que no viene con mi-os: `gestor instalar arke`.
- El clic derecho en un icono del escritorio lo abre, corta, copia, comprime en un `.zip`, elimina
  o le cambia el nombre (F2), le crea un acceso directo y enseña sus propiedades. En una carpeta,
  también abre una terminal y pega dentro. Eliminar es para siempre, y antes pregunta.
- El clic derecho en un hueco de la barra elige cómo se ve la búsqueda, los iconos de la bandeja,
  el lado de la pantalla, la alineación, el tamaño, si se esconde sola, si junta las ventanas de
  cada programa y si usa iconos más pequeños. Con varias juntas, al pulsar se elige cuál.
  También abre el administrador de tareas, como Ctrl+Mayús+Esc: es taskman, no el que traía
  RustShell.
- Al pulsar en la barra el programa que está delante, se minimiza. El borde derecho enseña el
  escritorio.
- El tiempo solo se consulta, en `wttr.in`, si se elige una ciudad.
- Los ajustes de Windows (pantalla, red, sonido…) no existen, y al pedirlos lo dice.
- No hay vistas en miniatura de las ventanas al pasar por la barra.

Para arrancar sin escritorio, da un programa: `cargo xtask run` con la ruta de uno.

### Consolas

Cada programa de consola que se abre desde una ventana sale en la suya, `consola.exe`, que hace
de `conhost.exe`. La de la pantalla entera, la principal, queda al fondo.

- La rueda enseña lo que ya ha pasado, hasta 3000 líneas, y al escribir se vuelve al final.
- Se marca texto arrastrando. El botón derecho lo copia o, si no hay nada marcado, pega.
  También valen Ctrl+Mayús+C y Ctrl+Mayús+V.
- Al cambiar el tamaño de la ventana cambia el de la consola, y el programa se entera.
- Al cerrarla, sus programas reciben `CTRL_CLOSE_EVENT` y tienen un segundo para acabar.

## Ventanas

Las ventanas se abren encima del escritorio. Para ver una de prueba:

```powershell
cargo xtask build
cargo xtask run target\x86_64-pc-windows-gnu\usuario\ventanas.exe
```

Haz clic dentro de la máquina virtual para que capture el ratón; la tecla Ctrl derecha
lo suelta. Alt+Tab pasa de una ventana a otra y a la consola, y Alt+F4 cierra.

El núcleo guarda las ventanas, reparte el teclado y el ratón y compone la pantalla.
`user32.dll` hace lo demás dentro de cada programa: clases, mensajes, marcos, menús,
diálogos de recursos y controles (botones, textos, barras de desplazamiento, `ListBox`,
`ComboBox` y `Edit`). `gdi32.dll` dibuja en la memoria del programa.

Una ventana puede tener otra forma, con `SetWindowRgn`: solo se ve, y solo recibe el ratón,
por esa zona. Los bordes no se suavizan; para eso está `UpdateLayeredWindow`.

Las letras de las ventanas son Selawik, con las medidas de Segoe UI, y las de ancho fijo
y la consola, Cousine, con las de Courier New. Están en `C:\Windows\Fonts` y las dibuja
la biblioteca `fontdue`; las de la consola se dibujan al compilar. `letras.exe` las
muestra a varios tamaños. Los signos que no tienen, como ★, ✓ o ⚙, salen de Noto Sans Symbols
y Noto Sans Symbols 2, que solo se cargan cuando aparece alguno. En la consola se encogen para
caber en una celda. No hay emojis de colores, y de los de un color solo están algunos.

Los programas modernos sacan sus iconos de otra letra, «Segoe Fluent Icons» (o «Segoe MDL2
Assets»), que no es libre. En su lugar viene `iconos.ttf`, con los de
[Fluent UI System Icons](https://github.com/microsoft/fluentui-system-icons), también de
Microsoft y con licencia MIT. Solo lleva los de `usuario/gestor/iconos.txt`, que dice qué dibujo
va en cada código de Windows: para añadir uno basta con una línea.

## Direct3D, Vulkan y OpenGL

mi-os no usa la tarjeta gráfica, pero ejecuta programas con Direct3D, Vulkan y OpenGL sin
instalar nada: los dibuja la CPU. Hay un programa de prueba de cada uno, con un triángulo que
gira:

```powershell
cargo xtask run target\x86_64-pc-windows-gnu\usuario\direct3d.exe
```

```powershell
cargo xtask run target\x86_64-pc-windows-gnu\usuario\vulkan.exe
```

```powershell
cargo xtask run target\x86_64-pc-windows-gnu\usuario\opengl.exe
```

| Qué | Quién lo hace | DLL |
|---|---|---|
| Direct3D 8, 9, 10 y 11 | [DXVK](https://github.com/doitsujin/dxvk), que lo convierte en Vulkan | `d3d8.dll`, `d3d9.dll`, `d3d10core.dll`, `d3d11.dll` y `dxgi.dll` |
| Vulkan 1.4 | lavapipe, de Mesa | `vulkan_lvp.dll`, que usa la `vulkan-1.dll` de mi-os |
| OpenGL 4.6 | llvmpipe, de Mesa | `opengl32.dll` |

- Las DLL ajenas están en `C:\Windows\Unix`, la última carpeta del `PATH`: valen antes las que
  lleve el programa a su lado, y las que se instalen con `gestor instalar dxvk`, `lavapipe` o
  `mesa`, por si hay una versión más nueva. Sus licencias están en `C:\Windows\DXVK`,
  `C:\Windows\Lavapipe` y `C:\Windows\Mesa`.
- La `vulkan-1.dll` propia pasa casi todo directamente a lavapipe. Solo le quita dos cosas que
  no le van bien: los formatos de ventana con el rojo delante, que enseña con los colores
  cambiados, y la extensión `VK_EXT_graphics_pipeline_library`, con la que Direct3D 9 se queda
  parado.
- lavapipe ocupa 55 MB y la OpenGL de Mesa, 58, en el disco. En la memoria solo están las
  partes que se usan, una vez para todos los programas, pero para arrancar tiene que caber la
  imagen entera. La máquina «mi-os» tiene 1024 MB.
- mi-os pone `GALLIVM_PERF=nopt`, con lo que las dos compilan los sombreadores en la mitad de
  tiempo: arke se abre un segundo antes. A cambio dibujan algo más despacio, entre un 6 y un
  10 % en las pruebas del triángulo. Con `set GALLIVM_PERF=` antes de abrir un programa desde
  la consola, los optimiza.
- Mesa no publica estas DLL compiladas. Salen de
  [build-mesa](https://github.com/mmozeiko/build-mesa), que las compila en GitHub.
- El administrador de tareas que viene con mi-os lleva al lado, en `C:\Windows\Taskman`, una
  `dxgi.dll` propia (`usuario/dxgi`) que dice que no hay tarjetas. Con la de DXVK gastaría
  95 MB en vez de 35, solo para preguntarlo. El que se instala con `gestor instalar taskman`
  no la lleva, así que sí los gasta.
- No está Direct3D 12, ni `d3d10.dll`, ni `d3dcompiler_47.dll`: un programa que compile sus
  sombreadores al arrancar tiene que traerla. Direct3D 8 y 10 vienen en DXVK, pero no se han
  probado.
- DXVK no escribe avisos. Para verlos hay que poner `DXVK_LOG_LEVEL=info`, y los deja en un
  archivo en la carpeta actual.
- Como en Windows, `gdi32.dll` pasa a `opengl32.dll` la elección del formato y el cambio
  de imagen (`SetPixelFormat`, `SwapBuffers`…).
- Los textos de `wglUseFontBitmaps` no salen, porque `GetGlyphOutlineA` siempre falla.

## Gestor de aplicaciones

`gestor.exe` va incluido en mi-os. Baja apps de sus repositorios oficiales en GitHub y
las instala en `C:\Apps`:

```
gestor lista [texto]        apps del catálogo, y si están instaladas
gestor info <app>           origen, licencia y última versión
gestor instalar <app>...    la última versión; con app@versión, esa
gestor ejecutar <app> ...   la ejecuta, y la instala antes si hace falta
gestor novedades            qué apps instaladas tienen una versión nueva
gestor actualizar [app]...  las pone al día
gestor quitar <app>...      las borra
gestor revisar <app>        qué le falta a mi-os para ejecutarla
```

Desde Windows se usa con `cargo xtask gestor <orden>`. Dentro de mi-os, `brush` y
`nushell` sirven de intérprete de comandos. Para tener una terminal:

```
cargo xtask gestor instalar brush
cargo xtask run
```

- Una app del catálogo no se puede abrir hasta instalarla: antes, brush contesta
  «command not found».
- Las apps instaladas se llaman por el nombre de su programa (`rg`, `bat`…). El gestor
  pone uno pequeño por cada orden en `C:\Apps\bin`, que está en el `PATH`; a las
  instaladas antes de que existiera, se las pone `gestor instalar <app>`.
- De un paquete que trae sus órdenes repetidas, juntas y sueltas, solo guarda las juntas.
- Abre archivos `.zip`, `.7z` y `.tar.gz`. Para un `.7z` puede necesitar tanta memoria como ocupe lo que
  lleva dentro.
- También instala bibliotecas, como `dxvk`, `lavapipe` y `mesa`. Se ponen en `C:\Apps\bin`, y las
  encuentra cualquier programa: las DLL se buscan en su carpeta, en la del sistema y, al
  final, en el `PATH`.
- También instala la letra de iconos, `gestor instalar iconos`. Ya viene con mi-os; sirve para
  tener una más nueva, que es la que usan los programas que se abran después. Como no publica
  versiones, la suya es el último cambio de ese archivo, y se comprueba con el SHA-1 de Git.
- Solo instala lo que está en `usuario/gestor/catalogo.txt`. Para añadir una app basta
  con una línea.
- Solo habla por HTTPS con servidores de GitHub, y comprueba el certificado y el
  SHA-256 que publica GitHub. Si un archivo antiguo no lo tiene, avisa.
- Si el autor no publica en GitHub, como el de SumatraPDF, la dirección y el SHA-256 salen de la
  ficha del programa en el repositorio de winget, y solo se baja del dominio que diga el
  catálogo.
- **Instalar no es ejecutar**: muchas piden todavía DLL o funciones que mi-os no tiene.
  Al instalarlas, el gestor dice cuáles. A veces funcionan igualmente, porque no llegan
  a usarlas.
- GitHub admite 60 consultas por hora sin cuenta. Cada versión se consulta una sola vez:
  el gestor guarda la respuesta en `C:\Apps\versiones.txt`. `novedades` no gasta ninguna.
- Si una instalación o actualización se corta, la versión anterior sigue intacta.

`cargo xtask apps [nombre]...` instala y usa cada app en una máquina temporal, según
`usuario/gestor/pruebas.txt`, y dice cuáles funcionan. Puede dar varias órdenes a cada
una, teclear en ella y comprobar lo que escribe. De los editores y demás programas
interactivos guarda una captura en `target/apps`, que hay que mirar.

De las 51 probadas, a 27 de diciembre de 2026:

- Hacen su trabajo (37): pinget, coreutils, ripgrep, grep, fd, findutils, sd, sed, diffutils, bat,
  eza, lsd, hexyl, dust, ouch, jaq, xan, choose, fend, hyperfine, difftastic, typst,
  nushell, brush, zoxide, starship, turso, xh, procs, viu, dfdu, just, rage, skim, boa,
  wasmi y resvg.
- Dibujan su pantalla (10): SumatraPDF, edit, kibi, helix, notepad0, taskman, arke, rustyard,
  bottom y yazi, aunque a este le faltan los iconos.
- En parte (1): zellij enseña su configuración y la lista de sesiones, pero al abrir una
  se queda parado. Necesita consolas virtuales (`CreatePseudoConsole`).
- No hacen su trabajo (2): miniserve no puede servir archivos, porque la red no admite
  conexiones entrantes, y trippy no puede seguir una ruta, porque no hay sockets `RAW`.
  Los dos lo dicen y acaban.
- No arrancan (1): a miro le falta `MSVCP140.dll`, la biblioteca de C++, que mi-os aún no tiene.

Lo que hay que saber al usar algunas: skim recibe la lista de otra orden, así que se usa
desde una consola como brush (`ls | sk`), y en el `justfile` hay que poner
`set shell := ["brush", "-c"]`, porque just busca por su cuenta `sh` y mi-os no lo trae.

SumatraPDF abre un PDF, pasa de página, busca texto y enseña sus menús en español. No imprime, y lo
avisa. Solo se ha probado con PDF, no con los demás formatos, y no se ha probado a buscar
actualizaciones.

arke es un explorador de archivos con ventana: crea carpetas, copia, pega, cambia nombres,
borra y abre archivos, también con el programa que se elija. Ocupa unos 110 MB de memoria,
porque aquí lo dibuja el procesador, y funciona con 512. No se entera de lo
que cambian otros programas en la carpeta que enseña (`ReadDirectoryChangesW`): hay que pulsar
F5. Su menú no tiene lo que añaden otros programas.

[Rustyard](https://github.com/rustyardorg/rustyard) es una tienda de programas hechos en Rust,
con ventana (`rustyard`) y con órdenes (`rustyard install hexyl`). Viene con mi-os, en
`C:\Windows\Rustyard`; si instalas otra versión con `gestor instalar rustyard`, se usa la tuya.
Los programas los baja de GitHub y los pone en `AppData\Local\rustyard\bin`, que está en el
`PATH`; con `rustyard install-with winget` los pide a `winget`. Su botón «Install» lo copia a
`AppData\Local` y deja un acceso directo en el menú Inicio.

Se actualiza con su botón, con `rustyard update rustyard` o, si la instaló el gestor, con
`gestor actualizar rustyard`. La que viene con mi-os sigue actualizada al reiniciar; vuelve a la de
la ISO si falta o si arrancas otra ISO que traiga una versión distinta.

La que viene, la que instala el gestor y la que se baja ella sola al actualizarse son la misma: la
suya con unos cambios, de [una copia](https://github.com/dcapape/rustyard/tree/mi-os) que mira cada
día si hay versión nueva, le pone los cambios, la compila y la publica. Se distinguen por el final,
como en `0.55.0-mios.1`. Si un cambio deja de encajar no publica nada y sigue valiendo la anterior.
Nadie las prueba en mi-os antes de publicarse. Los cambios son estos:

- **Sombras.** Es un fallo de iced, la biblioteca con la que dibuja: sin Direct3D 12 lo hace con el
  procesador, y al repintar solo un trozo de la ventana volvía a mezclar las sombras enteras sobre
  las que ya había, y se iban llenando de recuadros.
- **«Open» sirve con lo que instaló un `.msi`.** Solo buscaba en el `PATH`, y esos programas se
  apuntan en `App Paths`; además les pasaba el Direct3D 12 que elige para su ventana. Está pedido a
  sus autores en la [PR 702](https://github.com/rustyardorg/rustyard/pull/702).
- **Se actualiza desde la copia,** y no desde la suya. El catálogo de programas sí es el suyo.
- **Para quitar lo que venía en un `.msi`** abre la lista de `msiexec`.

La oficial, si la bajas de su web, también funciona, pero con esos fallos.

Desde Rustyard se puede instalar PhotoCraft, un editor de imágenes que viene en un `.msi` y ocupa
medio gigabyte. Al abrirse avisa de que dibuja con el procesador («Switched to CPU rendering»): hay
que cerrar ese aviso con Escape. Con «Keep Using CPU» lo recuerda, y ya no vuelve a abrirse, porque
ese modo usa Direct3D 12, que mi-os no tiene. Se arregla borrando `AppData\Roaming\Photocraft`.

Para ver qué hay en marcha sirven `procs`, que hace una lista, y `btm` (bottom), que se
actualiza solo y enseña también el procesador, la memoria, el disco y la red. `procs` se
oculta a sí mismo y a quien lo abre, así que sin nada más en marcha no enseña ninguno.
Falta por saber de quién es cada conexión de red, la temperatura y lo que se lee y escribe
en cada disco.

También funciona en Windows, con la variable `GESTOR_CARPETA` para elegir dónde
instala.

## `winget`

Para lo que no está en el catálogo del gestor, `winget` busca e instala programas del
catálogo de Windows. Es [Pinget](https://github.com/Devolutions/pinget), una versión hecha en
Rust que entiende sus órdenes. Viene con mi-os, en `C:\Windows\Pinget`, con su licencia. Si
instalas otra versión con `gestor instalar pinget`, `winget` usa la tuya.

```
winget search hexyl
winget install --id sharkdp.hexyl --exact
hexyl archivo.bin
winget uninstall --id sharkdp.hexyl --exact
```

- Instala los programas que vienen en un `.zip` o sueltos en un `.exe` (los «portables»). Los
  `.msi` y los `.msix` no: harían falta `msi.dll` y PowerShell. Tampoco los instaladores
  `.exe` de 32 bits, que son muchos; de los de 64 no se ha probado ninguno.
- Que un programa esté en el catálogo no quiere decir que funcione en mi-os.
- Muchos piden el paquete de Visual C++, y mi-os le dice que ya está, porque lleva
  `VCRUNTIME140.dll`. Los de C++ que además necesiten `MSVCP140.dll` no funcionarán.
- Los programas van a `AppData\Local\Microsoft\WinGet`, y sus órdenes son enlaces en la
  carpeta `Links`, que está en el `PATH`.
- Si `list` o `search` no encuentran nada, `winget` acaba con el código `0x8A150014`, como el de
  Windows. Pinget no lo hace, y hay programas que lo miran para saber si algo está instalado.

## Instalar paquetes `.msi`

`msiexec` los instala y los quita, con sus propias ventanas: una pregunta, el progreso y el
resultado. Lo usan Rustyard y otros programas, y se abre solo con un `.msi`:

```
msiexec /i app.msi                      instala; si ya está, ofrece quitarlo
msiexec /i app.msi /qn PROPIEDAD=valor  sin ventanas
msiexec /x {código del producto}        quita
msiexec /i app.msi /l*v diario.txt      apunta lo que va haciendo
```

- Copia los archivos, escribe en el registro, crea los accesos directos, las variables y los
  tipos de archivo, quita la versión anterior y comprueba las condiciones del paquete. Si algo
  falla o se cancela, deshace lo hecho. Termina con los códigos de Windows.
- Antes de empezar mira si cabe en el disco.
- `msiexec`, sin nada más, enseña lo que se ha instalado así, para quitarlo.
- No enseña las ventanas de cada paquete, así que no pregunta la carpeta: se le puede decir con
  su propiedad, que suele ser `INSTALLFOLDER` o `INSTALLDIR`.
- No ejecuta las acciones que son DLL o guiones, porque no hay `msi.dll`, ni registra servicios,
  letras u objetos COM. Si el paquete los tenía, al acabar dice cuáles.
- Nunca cambia un archivo que ya esté en `C:\Windows`.
- Lo que pone cada producto se apunta en `C:\Windows\Installer`, en vez de guardar el paquete
  entero, que puede ocupar mucho. Por eso para volver a instalarlo hace falta el `.msi`.
- Las variables se guardan en el registro, como en Windows, pero los programas nuevos aún no las
  reciben.

## Copiar archivos por SSH

`scp` viene con mi-os y copia archivos con otro equipo. Necesita una clave privada sin
frase en `C:\Users\usuario\.ssh\id_ed25519`, creada en otro sitio: no admite
contraseñas. `ssh` se instala aparte, con `gestor instalar puressh`.

```
ssh usuario@equipo                              la primera vez, para aceptar el servidor
scp C:\archivo.txt usuario@equipo:/ruta/        envía
scp usuario@equipo:/ruta/archivo.txt C:\copia   trae
```

Comprueba la huella antes de aceptar un servidor. Si `scp` no lo conoce, o si su clave ha
cambiado, se niega a conectar.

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
cargo xtask componentes preparar     # baja Limine, el arrancador, las fuentes, coreutils, notepad0, taskman, Pinget, Rustyard, los iconos, Mesa, lavapipe y DXVK, y compila el escritorio
```

Sin las herramientas de C++ de Visual Studio, Rust necesita el entorno GNU:
`rustup set default-host x86_64-pc-windows-gnu`.

## Estructura

- `kernel/`: el núcleo, sin bibliotecas externas dentro.
  - `build.rs`, `letters.rs`: las letras de la consola.
  - `arch/`: segmentos, excepciones y temporizador de x86-64.
  - `memory/`: marcos físicos, tablas de páginas y montón.
  - `scheduler.rs`, `stack.rs`, `sync.rs`: hilos, sus pilas y cerrojos.
  - `pe.rs`, `process.rs`: carga de ejecutables y creación de procesos.
  - `information.rs`: lo que los programas pueden saber de los demás procesos.
  - `syscall.rs`, `object.rs`, `port.rs`: llamadas al sistema, sus objetos y los puertos
    de finalización.
  - `pipe.rs`, `pipe/`: tuberías, con nombre (`\\.\pipe\…`) y sin él.
  - `window.rs`, `desktop.rs`, `input.rs`: ventanas, pantalla, teclado y ratón.
  - `power.rs`: apagar y reiniciar, por ACPI.
  - `fs/`: disco IDE, FAT32, su diario y archivos abiertos.
  - `net/`: tarjeta Intel e1000, IPv4, UDP, TCP, DHCP y las esperas de `\Device\Afd`,
    que usa `tokio`.
  - `tests.rs`: pruebas que se ejecutan dentro del núcleo.
- `comun/`: constantes y estructuras de NT que comparten todos.
- `usuario/`: `ntdll.dll` (llamadas al sistema, cargador de DLL, montón),
  `kernel32.dll`, `msvcrt.dll`, `combase.dll` y `oleaut32.dll` (COM), `shell32.dll`
  (carpetas, rutas, operaciones con archivos y descargas), `secur32.dll` (TLS),
  `crypt32.dll` (certificados, firmas y cifrado), `ws2_32.dll` (sockets y DNS), `iphlpapi.dll` (tarjetas de red),
  `user32.dll` (ventanas), `comctl32.dll` (controles comunes), `comdlg32.dll` (cuadros de
  abrir, guardar y demás), `msftedit.dll` (texto con formato), `gdi32.dll` y
  `msimg32.dll` (dibujo), `version.dll` (la versión de un archivo), `imm32.dll`,
  `dwmapi.dll` y `uxtheme.dll` (dicen que no hay), `winmm.dll`
  (avisos periódicos), `dwrite.dll` (letras), `gdiplus.dll` (dibujo e imágenes), `vulkan-1.dll` (pasa Vulkan a lavapipe), la
  `dxgi.dll` del administrador de tareas y `gestor.exe`, con el `lanzador.exe` que usa para
  las órdenes. `ordenes/` tiene las de Windows, como `dir`, y `reg.exe`; `regedit/`, el
  editor del registro; `msiexec/` instala los `.msi`, y `tzutil/` elige la zona horaria. `consola/` es la ventana de cada
  consola. `scp/` compila el de `puressh`, y `shutdown/` es también `halt`, `poweroff` y
  `reboot`.
  - `kernel32/src/registry/`: el registro, del que el núcleo no sabe nada.
- `programas/` y `ejemplos/`: programas de prueba; los segundos, enlazados como
  cualquier programa de Rust. `cargo xtask test comparar` los ejecuta en Windows y en
  mi-os, y exige la misma salida y el mismo código. Para el dibujo compara cada píxel.
  `cargo xtask test completas` hace lo mismo solo con `completas.exe`, que prueba funciones
  sueltas de `ole32`, `oleaut32`, `ws2_32` y `advapi32`, y luego, solo en mi-os, las demás.
  El registro se prueba solo en mi-os: `cargo xtask test registro` compara con lo que
  respondía Windows, guardado en `xtask/src/registro.txt`.
- `usuario/gestor/pruebas.txt` y `pruebas/`: cómo se usa cada app en `cargo xtask apps`, y
  los archivos con los que trabaja.
- `cortes/`: simula cortes de corriente sobre un disco en memoria.
- `xtask/`: genera la ISO de arranque y maneja VirtualBox.
- `limine.conf`: configuración del arrancador.

## Limitaciones actuales

- Varias CPU:
  - Hasta 64, y todas en un solo grupo.
  - El planificador guarda los hilos en una sola tabla, con un cerrojo para todas las CPU.
    Con unas pocas y decenas de hilos no se nota; con muchas más, sería un freno.
  - Las interrupciones de los dispositivos las atiende siempre la primera.
  - `GetLogicalProcessorInformationEx` no está: responde que no se admite. La otra,
    `GetLogicalProcessorInformation`, sí.
- Prioridades:
  - El planificador no las hereda al esperar un `Mutex`. A cambio, un hilo que lleva un
    segundo sin que le toque corre un momento por delante de los demás.
  - La clase de tiempo real se queda en alta, y los modos de ahorro y de segundo plano se
    aceptan sin que hagan nada.
- Los temporizadores (`SetWaitableTimer`) sirven para esperar, pero no llaman a una función
  del programa, y su precisión es de 10 ms. Los de `CreateThreadpoolTimer` sí la llaman.
- Los volcados de memoria (`MiniDumpWriteDump`) llevan los hilos, los módulos, la excepción y,
  si se piden, la memoria entera y su mapa. Lo demás que se pida no se añade.
- La red solo admite IPv4 y conexiones salientes: `listen` y `accept` fallan, y no hay
  sockets `RAW` ni operaciones de Winsock con `OVERLAPPED`. Para esperar a varios están
  `WSAEventSelect` y `WSAAsyncSelect`. De IPv6 solo se leen y se escriben las direcciones. La
  tarjeta se consulta cien veces por segundo, sin interrupciones.
- El gestor necesita una CPU con `RDRAND`; sin ella no puede cifrar y se niega.
- Las pruebas `red` y `gestor` necesitan Internet.
- `\Device\Afd` solo admite esperar por un socket en cada petición, que es como lo usa
  `mio`.
- Las tuberías con nombre solo comunican programas del mismo equipo, no se pueden listar
  con `FindFirstFile` y su servidor no puede hacerse pasar por el cliente.
- Los enlaces simbólicos (`CreateSymbolicLink`) solo se crean a archivos, no a carpetas, y no
  hay enlaces duros. FAT no los tiene: si se abre el disco desde otro sistema, se ven como
  archivos corrientes.
- El disco atiende una sola petición cada vez. Usa DMA e interrupciones; si el controlador
  no lo admite o falla, pasa a mover los datos con la CPU, que mientras tanto no hace nada
  más.
- No hay permisos de usuario: ejecutar como administrador es lo mismo que ejecutar.
- `ShellExecute` abre programas, archivos `.bat` y `.cmd`, y documentos: con el programa que
  tengan en `HKEY_CLASSES_ROOT` y, si no tienen, los `.txt`, `.log` e `.ini` con el bloc de
  notas. Con los demás pregunta con qué programa abrirlos, y se puede elegir uno para
  siempre. No abre carpetas ni direcciones de Internet, porque no tienen ninguno.
- La memoria no se ocupa hasta que se usa, y lo que se lee de un ejecutable es la misma para
  todos los programas que lo tengan abierto. No hay archivo de paginación: si se acaba, los
  programas que pidan más fallan. Se puede cambiar o borrar un ejecutable en marcha; antes,
  mi-os lo copia entero a la memoria.
- Si se mueve el destino de un acceso directo (`.lnk`), no se busca.
- Las consolas no tienen menú propio ni letra de otro tamaño, y no hay consolas virtuales
  (`CreatePseudoConsole`).
- Ventanas:
  - Aparte de la de iconos y las de signos, solo hay dos tipos de letra, cada uno con su
    negrita: los nombres de ancho fijo dan Cousine y los demás, Selawik. En las listas de
    letras salen los dos y los de Windows que miden lo mismo, `Courier New` y `Segoe UI`. La
    cursiva es la letra normal inclinada, no hay texto girado, y un programa no puede añadir
    las suyas.
  - La primera letra de ancho fijo de cada programa tarda entre 0,1 y 0,2 segundos.
  - `Edit` no sabe de escritura de derecha a izquierda ni de letras que se unen, solo
    deshace lo último y no da su memoria (`EM_GETHANDLE`). Las listas no se llenan con
    los archivos de una carpeta (`DlgDirList`).
  - De `comctl32.dll` faltan el calendario, las fechas, las direcciones IP, las animaciones,
    las teclas rápidas, el desplegable con iconos (`ComboBoxEx32`) y el paginador. La lista
    no tiene grupos, las pestañas no van en vertical y la barra de herramientas no se
    personaliza.
  - A la forma nueva de abrir y guardar (`IFileDialog`) le faltan las propiedades de los
    archivos, los filtros del programa (`SetFilter`) e `IFileDialog2`, y todos los cuadros
    de un programa recuerdan la misma carpeta. Los cuadros de color, letra y buscar no
    admiten las plantillas del programa.
  - Los punteros propios de un programa se ven como la flecha.
  - Lo pendiente de dibujar se guarda como un solo rectángulo.
  - Si un programa se cuelga, su ventana no se puede mover.
  - Los iconos de los archivos son dibujos propios, salvo los de los `.exe` que llevan el
    suyo y los lanzadores del gestor, que enseñan el del programa que abren.
  - No hay ventanas con forma ni atajos globales. De los ganchos (`SetWindowsHookEx`) para
    todos los programas solo están los del teclado y el ratón (`WH_KEYBOARD_LL` y
    `WH_MOUSE_LL`); los demás ven solo lo de un hilo del propio programa.
  - `dwrite.dll` no conoce la letra de iconos: solo `gdi32.dll`.
- Se siguen usando las tablas de páginas de Limine y no se recupera su memoria.

## Hitos

- [x] 1. Arrancar y escribir texto en pantalla
- [x] 2. Gestión de memoria, interrupciones y planificador
- [x] 3. Modo usuario y llamadas al sistema
- [x] 4. Cargador de ejecutables PE
- [x] 5. `ntdll` mínimo para un «hola mundo» de Windows
- [x] 6. Sistema de archivos y `kernel32`
- [x] 7. Ventanas y gráficos

Solo se usa documentación pública: nada de código filtrado ni descompilado de Windows.

## Licencia

Copyright © 2026 dcapape

mi-os es software libre: puedes usarlo, cambiarlo y distribuirlo según la licencia
[GPL, versión 3](LICENSE) o cualquier posterior. Se ofrece sin ninguna garantía.

Quien distribuya mi-os, modificado o no, tiene que dar también su código con esta licencia.
Los programas que se ejecutan en él no: una [excepción](EXCEPCION.md) deja que tengan la
licencia que quieran.

Lo ajeno conserva su propia licencia: está en [COMPONENTES.md](COMPONENTES.md).
