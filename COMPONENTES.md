# Componentes de mi-os

Todo lo ajeno que usa mi-os. Este archivo lo genera `cargo xtask componentes`: no lo edites a mano.

- `cargo xtask componentes novedades` dice qué tiene una versión nueva.
- `cargo xtask componentes actualizar <nombre>` la cambia y pasa las pruebas; si fallan, lo deja como estaba.

## Herramientas

| Nombre | Versión | Licencia | Para qué |
|---|---|---|---|
| [rust](https://github.com/rust-lang/rust) | 1.101.0 | MIT OR Apache-2.0 | compilador y bibliotecas `core` y `alloc` |
| [limine](https://github.com/limine-bootloader/limine) | 12.12.0 | BSD-2-Clause | cargador de arranque, dentro de la ISO |
| [mesa](https://github.com/mmozeiko/build-mesa) | 26.3.3 | MIT AND Apache-2.0 WITH LLVM-exception | OpenGL dibujado por la CPU, que viene con mi-os como `opengl32.dll`; esa dirección es de quien la compila, y el código es de https://gitlab.freedesktop.org/mesa/mesa |
| [lavapipe](https://github.com/mmozeiko/build-mesa) | 26.3.3 | MIT AND Apache-2.0 WITH LLVM-exception | Vulkan dibujado por la CPU, también de Mesa, que viene con mi-os como `vulkan_lvp.dll`; lo usa la `vulkan-1.dll` propia |
| [dxvk](https://github.com/doitsujin/dxvk) | 3.2.1 | Zlib AND MIT | Direct3D 8, 9, 10 y 11, convertido en Vulkan; viene con mi-os |
| [coreutils](https://github.com/uutils/coreutils) | 0.13.0 | MIT | `ls`, `cp`, `cat`, `sort` y las demás órdenes de Unix, que vienen con mi-os |
| [notepad0](https://github.com/claudehenchoz/notepad0) | 0.2.0 | GPL-3.0-or-later | el bloc de notas que viene con mi-os, un programa aparte que se abre con `notepad` |
| [taskman](https://github.com/aufkrawall/taskman) | 0.1.47 | MIT | el administrador de tareas que viene con mi-os, un programa aparte que se abre con `taskmgr` |
| [pinget](https://github.com/Devolutions/pinget) | 0.16.0 | MIT | instala programas del catálogo de Windows; viene con mi-os, un programa aparte que se abre con `winget` |
| [rustshell](https://github.com/dcapape/RustShell) | 7cc23c3fd9cb | MIT | el escritorio, con su barra de tareas y su menú Inicio, que viene con mi-os y se abre al encender; es una copia con cambios de https://github.com/Alttrest/RustShell, en la rama `mi-os` |
| [rustyard](https://github.com/dcapape/rustyard) | 0.55.0-mios.1 | MIT | tienda de programas hechos en Rust, con ventana y con órdenes; viene con mi-os, un programa aparte; es Rustyard (rustyardorg/rustyard) con los cambios de la rama `mi-os` de esa copia, que la compila |
| [brotli](https://github.com/google/brotli) | RFC 7932 | MIT | solo su diccionario de palabras (`usuario/dwrite/brotli/diccionario.bin`), con el que `dwrite.dll` abre las fuentes WOFF2; el código que lo usa es propio |

## Fuentes

| Nombre | Versión | Licencia | Para qué |
|---|---|---|---|
| [selawik](https://github.com/microsoft/Selawik) | 1.01 | OFL-1.1 | letra de las ventanas, con las medidas de Segoe UI |
| [cousine](https://github.com/google/fonts/tree/main/ofl/cousine) | e7c22d9f3e21 | OFL-1.1 | letra de la consola y la de ancho fijo, con las medidas de Courier New |
| [notosanssymbols2](https://github.com/google/fonts/tree/main/ofl/notosanssymbols2) | 8b0a1d0f5983 | OFL-1.1 | signos que no tienen las otras letras, como ★ y ✓ |
| [notosanssymbols](https://github.com/google/fonts/tree/main/ofl/notosanssymbols) | 8b0a1d0f5983 | OFL-1.1 | más signos, como ⚙ y ↗ |
| [iconos](https://github.com/microsoft/fluentui-system-icons) | b9d852d0c2b4 | MIT | la letra de iconos, con los códigos de «Segoe Fluent Icons»; de ella solo viene lo que hay en `usuario/gestor/iconos.txt` |

## Bibliotecas elegidas

`fontdue` dibuja las letras: al compilar, las de la consola, y dentro de `gdi32.dll`, las de las ventanas. `ttf-parser` lee las fuentes en `dwrite.dll`. `tiny-skia` rellena las figuras de `d2d1.dll`, y `tiny-skia-path` es de `gdiplus.dll`. `weezl` y `zune-jpeg` abren las imágenes GIF y JPEG de `oleaut32.dll` y `gdiplus.dll`. `puressh` trae `scp.exe`, `ash` solo la usa `vulkan.exe`, y las demás, `gestor.exe` y, para comprobar certificados, `crypt32.dll`.

| Nombre | Versión | Licencia | Para qué |
|---|---|---|---|
| [aes](https://github.com/RustCrypto/block-ciphers) | 0.9.4 | MIT OR Apache-2.0 | cifrado AES de `BCryptEncrypt` y `BCryptDecrypt`, en `crypt32.dll` |
| [ash](https://github.com/ash-rs/ash) | 0.38.0+1.3.281 | MIT OR Apache-2.0 | llamar a Vulkan desde `vulkan.exe`, el programa de prueba |
| [cab](https://github.com/mdsteele/rust-cab) | 0.6.0 | MIT | crear los archivos comprimidos de los `.msi` de prueba, en `paquetes.exe` |
| [compcol](https://github.com/KarpelesLab/compcol) | 0.8.3 | MIT | descomprimir los 7z en el gestor |
| [fontdue](https://github.com/mooman219/fontdue) | 0.9.5 | MIT OR Apache-2.0 OR Zlib | dibujar las letras de las fuentes |
| [getrandom](https://github.com/rust-random/getrandom) | 0.4.4 | MIT OR Apache-2.0 | punto de entrada de los números aleatorios, que da la CPU |
| [ghash](https://github.com/RustCrypto/universal-hashes) | 0.6.0 | Apache-2.0 OR MIT | comprobar en AES-GCM que los datos no han cambiado, en `crypt32.dll` |
| [harfrust](https://github.com/harfbuzz/harfrust) | 0.3.2 | MIT | elegir y juntar las letras de cada escritura en `dwrite.dll` |
| [hmac](https://github.com/RustCrypto/MACs) | 0.13.0 | MIT OR Apache-2.0 | firmar resúmenes con una clave y sacar claves de otras, en `crypt32.dll` |
| [libm](https://github.com/rust-lang/compiler-builtins) | 0.2.16 | MIT | senos, raíces, potencias y redondeos en `gdi32.dll`, `d2d1.dll`, `dwrite.dll` y `gdiplus.dll` |
| [lzxd](https://github.com/Lonami/lzxd) | 0.2.6 | MIT OR Apache-2.0 | descomprimir los archivos de los paquetes `.msi` en `msiexec.exe` |
| [md-5](https://github.com/RustCrypto/hashes) | 0.11.0 | MIT OR Apache-2.0 | resúmenes MD5 de `CryptCreateHash`, en `kernel32.dll` |
| [miniz_oxide](https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide) | 0.9.1 | MIT OR Zlib OR Apache-2.0 | descomprimir los ZIP, los iconos en PNG de `user32.dll`, las fuentes WOFF de `dwrite.dll` y las imágenes de `gdiplus.dll` |
| [msi](https://github.com/mdsteele/rust-msi) | 0.11.1 | MIT | leer los paquetes `.msi` en `msiexec.exe`, y crear los de prueba |
| [p256](https://github.com/RustCrypto/elliptic-curves) | 0.14.0 | Apache-2.0 OR MIT | firmas y claves de la curva P-256, en `crypt32.dll` |
| [p384](https://github.com/RustCrypto/elliptic-curves) | 0.14.0 | Apache-2.0 OR MIT | firmas y claves de la curva P-384, en `crypt32.dll` |
| [puressh](https://github.com/KarpelesLab/puressh) | 0.2.10 | MIT | el programa `scp.exe`, para copiar archivos por SSH |
| [rsa](https://github.com/RustCrypto/RSA) | 0.10.0 | MIT OR Apache-2.0 | firmas y cifrado RSA de las funciones `BCrypt`, en `crypt32.dll` |
| [rustls](https://github.com/rustls/rustls) | 0.23.49 | Apache-2.0 OR ISC OR MIT | protocolo TLS 1.3 en el gestor, y sus tipos en `crypt32.dll` |
| [rustls-rustcrypto](https://github.com/RustCrypto/rustls-rustcrypto) | 0.1.0-pre.0 | MIT OR Apache-2.0 | une `rustls` con los algoritmos de RustCrypto |
| [rustls-webpki](https://github.com/rustls/webpki) | 0.103.17 | ISC | comprobar los certificados en `crypt32.dll`; es la que usa `rustls` |
| [schannel](https://github.com/steffengy/schannel-rs) | 0.1.31 | MIT | probar las conexiones cifradas desde `certificados.exe`, como las usan los programas de Rust |
| [sha1](https://github.com/RustCrypto/hashes) | 0.11.0 | MIT OR Apache-2.0 | resúmenes SHA-1 de `CryptCreateHash`, en `kernel32.dll` |
| [sha2](https://github.com/RustCrypto/hashes) | 0.11.3 | MIT OR Apache-2.0 | comprobar el SHA-256 de cada descarga, y los resúmenes SHA-2 de `CryptCreateHash` |
| [tar-no-std](https://github.com/phip1611/tar-no-std) | 0.6.0 | MIT | leer los tar en el gestor |
| [tiny-skia](https://github.com/RazrFalcon/tiny-skia) | 0.11.4 | BSD-3-Clause | rellenar las figuras de Direct2D, en `d2d1.dll` |
| [tiny-skia-path](https://github.com/linebender/tiny-skia/tree/master/path) | 0.12.0 | BSD-3-Clause | el contorno de las líneas gruesas y de trazos en `gdiplus.dll` |
| [tokio](https://github.com/tokio-rs/tokio) | 1.47.1 | MIT | probar las tuberías con nombre desde `tuberias_tokio.exe`, como las usan los programas de Rust |
| [ttf-parser](https://github.com/harfbuzz/ttf-parser) | 0.25.1 | MIT OR Apache-2.0 | leer las medidas y los contornos de las fuentes en `dwrite.dll` |
| [unicode-bidi](https://github.com/servo/unicode-bidi) | 0.3.18 | MIT OR Apache-2.0 | ordenar los textos que mezclan los dos sentidos, en `dwrite.dll` |
| [unicode-linebreak](https://github.com/axelf4/unicode-linebreak) | 0.1.5 | Apache-2.0 | por dónde se puede partir una línea, en `dwrite.dll` |
| [unicode-normalization](https://github.com/unicode-rs/unicode-normalization) | 0.1.26 | (MIT OR Apache-2.0) AND Unicode-3.0 | juntar y separar letras y acentos en `NormalizeString` y `FoldStringW`, de `kernel32.dll` |
| [unicode-script](https://github.com/unicode-rs/unicode-script) | 0.5.9 | MIT OR Apache-2.0 | de qué escritura es cada letra, en `dwrite.dll` |
| [webpki-roots](https://github.com/rustls/webpki-roots) | 1.0.12 | CDLA-Permissive-2.0 | autoridades de certificación en las que se confía |
| [weezl](https://github.com/image-rs/weezl) | 0.2.1 | MIT OR Apache-2.0 | descomprimir los GIF en `oleaut32.dll`, y también los TIFF en `gdiplus.dll` |
| [zune-core](https://github.com/etemesi254/zune-image) | 0.5.6 | MIT OR Apache-2.0 OR Zlib | lo común de `zune-jpeg` |
| [zune-jpeg](https://github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg) | 0.5.19 | MIT OR Apache-2.0 OR Zlib | leer los JPEG en `oleaut32.dll` y `gdiplus.dll` |

## Bibliotecas que traen las anteriores

Son 108, con la versión exacta fijada en `Cargo.lock`.

| Nombre | Versión | Licencia |
|---|---|---|
| [adler2](https://github.com/oyvindln/adler2) | 2.0.1 | 0BSD OR MIT OR Apache-2.0 |
| [aead](https://github.com/RustCrypto/traits) | 0.6.1 | MIT OR Apache-2.0 |
| [aes-gcm](https://github.com/RustCrypto/AEADs) | 0.11.1 | Apache-2.0 OR MIT |
| [allocator-api2](https://github.com/zakarumych/allocator-api2) | 0.2.22 | MIT OR Apache-2.0 |
| [arrayref](https://github.com/droundy/arrayref) | 0.3.9 | BSD-2-Clause |
| [arrayvec](https://github.com/bluss/arrayvec) | 0.7.9 | MIT OR Apache-2.0 |
| [autocfg](https://github.com/cuviper/autocfg) | 1.5.2 | Apache-2.0 OR MIT |
| [base16ct](https://github.com/RustCrypto/formats) | 1.0.0 | Apache-2.0 OR MIT |
| [base64ct](https://github.com/RustCrypto/formats) | 1.8.3 | Apache-2.0 OR MIT |
| [bitflags](https://github.com/bitflags/bitflags) | 2.13.2 | MIT OR Apache-2.0 |
| [block-buffer](https://github.com/RustCrypto/utils) | 0.12.3 | MIT OR Apache-2.0 |
| [bytemuck](https://github.com/Lokathor/bytemuck) | 1.25.2 | Zlib OR Apache-2.0 OR MIT |
| [bytemuck_derive](https://github.com/Lokathor/bytemuck) | 1.12.1 | Zlib OR Apache-2.0 OR MIT |
| [byteorder](https://github.com/BurntSushi/byteorder) | 1.5.1 | Unlicense OR MIT |
| [bytes](https://github.com/tokio-rs/bytes) | 1.12.2 | MIT |
| [cfb](https://github.com/mdsteele/rust-cfb) | 0.16.0 | MIT |
| [cfg-if](https://github.com/rust-lang/cfg-if) | 1.0.5 | MIT OR Apache-2.0 |
| [chacha20](https://github.com/RustCrypto/stream-ciphers) | 0.10.2 | MIT OR Apache-2.0 |
| [chacha20poly1305](https://github.com/RustCrypto/AEADs) | 0.11.0 | Apache-2.0 OR MIT |
| [cipher](https://github.com/RustCrypto/traits) | 0.5.3 | MIT OR Apache-2.0 |
| [cmov](https://github.com/RustCrypto/utils) | 0.5.4 | Apache-2.0 OR MIT |
| [const-oid](https://github.com/RustCrypto/formats) | 0.10.3 | Apache-2.0 OR MIT |
| [core_detect](https://github.com/thomcc/core_detect) | 1.0.0 | MIT OR Apache-2.0 |
| [core_maths](https://github.com/robertbastian/core_maths) | 0.1.1 | MIT |
| [cpubits](https://github.com/RustCrypto/utils) | 0.1.1 | MIT OR Apache-2.0 |
| [cpufeatures](https://github.com/RustCrypto/utils) | 0.3.2 | MIT OR Apache-2.0 |
| [crc32fast](https://github.com/srijs/rust-crc32fast) | 1.5.6 | MIT OR Apache-2.0 |
| [crypto-bigint](https://github.com/RustCrypto/crypto-bigint) | 0.7.12 | Apache-2.0 OR MIT |
| [crypto-common](https://github.com/RustCrypto/traits) | 0.2.2 | MIT OR Apache-2.0 |
| [crypto-primes](https://github.com/entropyxyz/crypto-primes) | 0.7.2 | Apache-2.0 OR MIT |
| [ctr](https://github.com/RustCrypto/block-modes) | 0.10.1 | MIT OR Apache-2.0 |
| [ctutils](https://github.com/RustCrypto/utils) | 0.4.9 | Apache-2.0 OR MIT |
| [curve25519-dalek](https://github.com/dalek-cryptography/curve25519-dalek/tree/main/curve25519-dalek) | 5.1.0 | BSD-3-Clause |
| [curve25519-dalek-derive](https://github.com/dalek-cryptography/curve25519-dalek) | 0.1.1 | MIT OR Apache-2.0 |
| [der](https://github.com/RustCrypto/formats) | 0.8.3 | Apache-2.0 OR MIT |
| [deranged](https://github.com/jhpratt/deranged) | 0.5.9 | MIT OR Apache-2.0 |
| [digest](https://github.com/RustCrypto/traits) | 0.11.3 | MIT OR Apache-2.0 |
| [ecdsa](https://github.com/RustCrypto/signatures) | 0.17.1 | Apache-2.0 OR MIT |
| [ed25519](https://github.com/RustCrypto/signatures) | 3.0.0 | Apache-2.0 OR MIT |
| [ed25519-dalek](https://github.com/dalek-cryptography/curve25519-dalek/tree/main/ed25519-dalek) | 3.0.0 | BSD-3-Clause |
| [elliptic-curve](https://github.com/RustCrypto/traits) | 0.14.3 | Apache-2.0 OR MIT |
| [encoding_rs](https://github.com/hsivonen/encoding_rs) | 0.8.44 | (Apache-2.0 OR MIT) AND BSD-3-Clause |
| [equivalent](https://github.com/indexmap-rs/equivalent) | 1.0.3 | Apache-2.0 OR MIT |
| [ff](https://github.com/zkcrypto/ff) | 0.14.0 | MIT OR Apache-2.0 |
| [flate2](https://github.com/rust-lang/flate2-rs) | 1.2.0 | MIT OR Apache-2.0 |
| [fnv](https://github.com/servo/rust-fnv) | 1.0.7 | Apache-2.0 OR MIT |
| [foldhash](https://github.com/orlp/foldhash) | 0.1.5 | Zlib |
| [font-types](https://github.com/googlefonts/fontations) | 0.10.1 | MIT OR Apache-2.0 |
| [group](https://github.com/zkcrypto/group) | 0.14.0 | MIT OR Apache-2.0 |
| [hashbrown](https://github.com/rust-lang/hashbrown) | 0.15.5 | MIT OR Apache-2.0 |
| [hkdf](https://github.com/RustCrypto/KDFs/) | 0.13.0 | MIT OR Apache-2.0 |
| [hybrid-array](https://github.com/RustCrypto/hybrid-array) | 0.4.16 | MIT OR Apache-2.0 |
| [inout](https://github.com/RustCrypto/utils) | 0.2.6 | MIT OR Apache-2.0 |
| [libc](https://github.com/rust-lang/libc) | 0.2.192 | MIT OR Apache-2.0 |
| [log](https://github.com/rust-lang/log) | 0.4.35 | MIT OR Apache-2.0 |
| [mio](https://github.com/tokio-rs/mio) | 1.0.4 | MIT |
| [multiversion_no_op](https://github.com/hsivonen/multiversion_no_op) | 1.0.0 | Apache-2.0 OR MIT |
| [num-conv](https://github.com/jhpratt/num-conv) | 0.2.2 | MIT OR Apache-2.0 |
| [num-traits](https://github.com/rust-num/num-traits) | 0.2.19 | MIT OR Apache-2.0 |
| [once_cell](https://github.com/matklad/once_cell) | 1.21.4 | MIT OR Apache-2.0 |
| [paste](https://github.com/dtolnay/paste) | 1.0.15 | MIT OR Apache-2.0 |
| [pem-rfc7468](https://github.com/RustCrypto/formats) | 1.0.0 | Apache-2.0 OR MIT |
| [pin-project-lite](https://github.com/taiki-e/pin-project-lite) | 0.2.19 | Apache-2.0 OR MIT |
| [pkcs1](https://github.com/RustCrypto/formats) | 0.8.0 | Apache-2.0 OR MIT |
| [pkcs8](https://github.com/RustCrypto/formats) | 0.11.0 | Apache-2.0 OR MIT |
| [poly1305](https://github.com/RustCrypto/universal-hashes) | 0.9.1 | Apache-2.0 OR MIT |
| [polyval](https://github.com/RustCrypto/universal-hashes) | 0.7.3 | Apache-2.0 OR MIT |
| [powerfmt](https://github.com/jhpratt/powerfmt) | 0.2.1 | MIT OR Apache-2.0 |
| [primefield](https://github.com/RustCrypto/elliptic-curves) | 0.14.0 | Apache-2.0 OR MIT |
| [primeorder](https://github.com/RustCrypto/elliptic-curves) | 0.14.0 | Apache-2.0 OR MIT |
| [proc-macro2](https://github.com/dtolnay/proc-macro2) | 1.0.109 | MIT OR Apache-2.0 |
| [purecrypto](https://github.com/KarpelesLab/purecrypto) | 0.10.9 | MIT |
| [quote](https://github.com/dtolnay/quote) | 1.0.47 | MIT OR Apache-2.0 |
| [rand_core](https://github.com/rust-random/rand_core) | 0.10.1 | MIT OR Apache-2.0 |
| [read-fonts](https://github.com/googlefonts/fontations) | 0.35.0 | MIT OR Apache-2.0 |
| [rfc6979](https://github.com/RustCrypto/signatures) | 0.6.0 | Apache-2.0 OR MIT |
| [rustc_version](https://github.com/djc/rustc-version-rs) | 0.4.1 | MIT OR Apache-2.0 |
| [rustls-pki-types](https://github.com/rustls/pki-types) | 1.16.0 | MIT OR Apache-2.0 |
| [rustversion](https://github.com/dtolnay/rustversion) | 1.0.23 | MIT OR Apache-2.0 |
| [scopeguard](https://github.com/bluss/scopeguard) | 1.2.0 | MIT OR Apache-2.0 |
| [sec1](https://github.com/RustCrypto/formats) | 0.8.1 | Apache-2.0 OR MIT |
| [semver](https://github.com/dtolnay/semver) | 1.0.28 | MIT OR Apache-2.0 |
| [signature](https://github.com/RustCrypto/traits) | 3.0.0 | Apache-2.0 OR MIT |
| [simd-adler32](https://github.com/mcountryman/simd-adler32) | 0.3.10 | MIT |
| [simdutf8](https://github.com/rusticstuff/simdutf8) | 0.1.5 | MIT OR Apache-2.0 |
| [smallvec](https://github.com/smallvec/smallvec) | 1.16.6 | MIT OR Apache-2.0 |
| [socket2](https://github.com/rust-lang/socket2) | 0.6.0 | MIT OR Apache-2.0 |
| [spki](https://github.com/RustCrypto/formats) | 0.8.1 | Apache-2.0 OR MIT |
| [strict-num](https://github.com/RazrFalcon/strict-num) | 0.1.1 | MIT |
| [subtle](https://github.com/dalek-cryptography/subtle) | 2.6.1 | BSD-3-Clause |
| [syn](https://github.com/dtolnay/syn) | 2.0.119 | MIT OR Apache-2.0 |
| [syn](https://github.com/dtolnay/syn) | 3.0.10 | MIT OR Apache-2.0 |
| [time](https://github.com/time-rs/time) | 0.3.55 | MIT OR Apache-2.0 |
| [time-core](https://github.com/time-rs/time) | 0.1.9 | MIT OR Apache-2.0 |
| [tinyvec](https://github.com/Lokathor/tinyvec) | 1.13.3 | Zlib OR Apache-2.0 OR MIT |
| [tokio-macros](https://github.com/tokio-rs/tokio) | 2.5.0 | MIT |
| [typenum](https://github.com/paholg/typenum) | 1.20.1 | MIT OR Apache-2.0 |
| [unicode-ident](https://github.com/dtolnay/unicode-ident) | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| [universal-hash](https://github.com/RustCrypto/traits) | 0.6.1 | MIT OR Apache-2.0 |
| [untrusted](https://github.com/briansmith/untrusted) | 0.9.0 | ISC |
| [uuid](https://github.com/uuid-rs/uuid) | 1.30.0 | Apache-2.0 OR MIT |
| [web-time](https://github.com/daxpedda/web-time) | 1.1.0 | MIT OR Apache-2.0 |
| [windows-sys](https://github.com/microsoft/windows-rs) | 0.59.0 | MIT OR Apache-2.0 |
| [windows-targets](https://github.com/microsoft/windows-rs) | 0.52.6 | MIT OR Apache-2.0 |
| [windows_x86_64_gnu](https://github.com/microsoft/windows-rs) | 0.52.6 | MIT OR Apache-2.0 |
| [wnaf](https://github.com/RustCrypto/elliptic-curves) | 0.14.1 | Apache-2.0 OR MIT |
| [x25519-dalek](https://github.com/dalek-cryptography/curve25519-dalek/tree/main/x25519-dalek) | 3.0.0 | BSD-3-Clause |
| [zeroize](https://github.com/RustCrypto/utils) | 1.9.2 | Apache-2.0 OR MIT |

## Apps que instala el gestor

No van dentro de mi-os. `gestor instalar` baja la última versión del repositorio oficial, y `gestor novedades` y `gestor actualizar` las mantienen al día.

| Nombre | Licencia | Para qué |
|---|---|---|
| [coreutils](https://github.com/uutils/coreutils) | MIT | ls, cp, cat, sort y demás órdenes básicas |
| [ripgrep](https://github.com/BurntSushi/ripgrep) | Unlicense OR MIT | buscar texto, muy rápido |
| [grep](https://github.com/uutils/grep) | MIT | grep compatible con GNU |
| [fd](https://github.com/sharkdp/fd) | MIT OR Apache-2.0 | buscar archivos por nombre |
| [findutils](https://github.com/uutils/findutils) | MIT | find y xargs |
| [sd](https://github.com/chmln/sd) | MIT | buscar y reemplazar |
| [sed](https://github.com/uutils/sed) | MIT | editar texto línea a línea |
| [diffutils](https://github.com/uutils/diffutils) | MIT OR Apache-2.0 | diff y cmp |
| [bat](https://github.com/sharkdp/bat) | MIT OR Apache-2.0 | cat con colores |
| [eza](https://github.com/eza-community/eza) | EUPL-1.2 | ls moderno |
| [lsd](https://github.com/lsd-rs/lsd) | Apache-2.0 | ls con iconos |
| [hexyl](https://github.com/sharkdp/hexyl) | MIT OR Apache-2.0 | visor hexadecimal |
| [viu](https://github.com/atanunq/viu) | MIT | ver imágenes en la consola |
| [dust](https://github.com/bootandy/dust) | Apache-2.0 | qué ocupa el disco |
| [dfdu](https://github.com/jordond/dfdu) | MIT | mapa del disco, interactivo |
| [ouch](https://github.com/ouch-org/ouch) | MIT | comprimir y descomprimir |
| [jaq](https://github.com/01mf02/jaq) | MIT | consultar JSON, como jq |
| [xan](https://github.com/medialab/xan) | Unlicense OR MIT | tablas CSV |
| [choose](https://github.com/theryangeary/choose) | GPL-3.0-or-later | cut más sencillo |
| [fend](https://github.com/printfn/fend) | MIT | calculadora con unidades |
| [hyperfine](https://github.com/sharkdp/hyperfine) | MIT OR Apache-2.0 | medir tiempos |
| [just](https://github.com/casey/just) | CC0-1.0 | lanzador de tareas |
| [difftastic](https://github.com/Wilfred/difftastic) | MIT | diferencias que entienden el código |
| [rage](https://github.com/str4d/rage) | MIT OR Apache-2.0 | cifrar archivos |
| [typst](https://github.com/typst/typst) | Apache-2.0 | generar PDF |
| [procs](https://github.com/dalance/procs) | MIT | lista de procesos |
| [pinget](https://github.com/Devolutions/pinget) | MIT | instalar programas del catálogo de winget |
| [rustyard](https://github.com/dcapape/rustyard) | MIT | tienda de apps hechas en Rust, con ventana y con órdenes |
| [edit](https://github.com/microsoft/edit) | MIT | editor de texto de Microsoft |
| [kibi](https://github.com/ilai-deutel/kibi) | MIT OR Apache-2.0 | editor mínimo |
| [nushell](https://github.com/nushell/nushell) | MIT | intérprete de comandos |
| [brush](https://github.com/reubeno/brush) | MIT | intérprete compatible con bash |
| [yazi](https://github.com/sxyazi/yazi) | MIT | gestor de archivos |
| [bottom](https://github.com/ClementTsang/bottom) | MIT | monitor del sistema |
| [helix](https://github.com/helix-editor/helix) | MPL-2.0 | editor avanzado |
| [skim](https://github.com/skim-rs/skim) | MIT | búsqueda difusa |
| [zoxide](https://github.com/ajeetdsouza/zoxide) | MIT | cd inteligente |
| [starship](https://github.com/starship/starship) | ISC | indicador de comandos |
| [zellij](https://github.com/zellij-org/zellij) | MIT | varios paneles |
| [boa](https://github.com/boa-dev/boa) | Unlicense OR MIT | JavaScript |
| [wasmi](https://github.com/wasmi-labs/wasmi) | MIT OR Apache-2.0 | ejecutar WebAssembly |
| [turso](https://github.com/tursodatabase/turso) | MIT | base de datos compatible con SQLite |
| [xh](https://github.com/ducaale/xh) | MIT | peticiones HTTP |
| [miniserve](https://github.com/svenstaro/miniserve) | MIT | compartir archivos por HTTP |
| [trippy](https://github.com/fujiapple852/trippy) | Apache-2.0 | ping y traceroute |
| [puressh](https://github.com/KarpelesLab/puressh) | MIT | entrar en otro equipo por SSH; no trae scp |
| [resvg](https://github.com/linebender/resvg) | Apache-2.0 OR MIT | convertir SVG en PNG |
| [doukutsu-rs](https://github.com/doukutsu-rs/doukutsu-rs) | MIT | motor de Cave Story |
| [oculante](https://github.com/woelper/oculante) | MIT | visor de imágenes |
| [sumatrapdf](https://github.com/sumatrapdfreader/sumatrapdf) | GPL-3.0-only | visor de PDF, ePub y cómics |
| [miro](https://github.com/vincent-uden/miro) | AGPL-3.0-only | visor de PDF |
| [alacritty](https://github.com/alacritty/alacritty) | Apache-2.0 OR MIT | terminal |
| [arke](https://github.com/Koimsurai/Arke) | AGPL-3.0-only | explorador de archivos |
| [rustyfiles](https://github.com/gelenmedya/rustyfiles) | MIT | explorador de archivos |
| [argus](https://github.com/Ray-lea/Argus) | AGPL-3.0-or-later | administrador de tareas |
| [taskman](https://github.com/aufkrawall/taskman) | MIT | administrador de tareas con ventana; se abre con «taskmgr» |
| [notepad0](https://github.com/claudehenchoz/notepad0) | GPL-3.0-or-later | bloc de notas como el de Windows 7; se abre con «notepad» |
| [lapce](https://github.com/lapce/lapce) | Apache-2.0 | editor de código |
| [mesa](https://github.com/mmozeiko/build-mesa) | MIT | OpenGL dibujado por la CPU, de Mesa |
| [lavapipe](https://github.com/mmozeiko/build-mesa) | MIT | Vulkan dibujado por la CPU, de Mesa |
| [dxvk](https://github.com/doitsujin/dxvk) | Zlib | Direct3D 8, 9, 10 y 11, convertido en Vulkan |
| [servo](https://github.com/servo/servo) | MPL-2.0 | motor web |
| [iconos](https://github.com/microsoft/fluentui-system-icons) | MIT | los iconos de Windows 11, para los programas que piden «Segoe Fluent Icons»; ya vienen con mi-os |
