#!/bin/sh
# Genera los `.pfx` con los que `windows_commands.exe` prueba las claves privadas, y el
# certificado con el que está firmado `firmado.bin`. Sus claves son públicas: solo sirven para
# esto, y nadie tiene que fiarse de ellos. Necesita OpenSSL.
set -e
cd "$(dirname "$0")"
temporary=$(mktemp -d)
trap 'rm -rf "$temporary"' EXIT
# Git Bash cambiaría «/CN=…» por una ruta.
export MSYS_NO_PATHCONV=1

# Como los hacen ahora: AES-256 y SHA-256. Con quien lo ha emitido.
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 8000 \
    -subj "/CN=mi-os raiz con claves" -keyout "$temporary/ca.key" -out "$temporary/ca.pem"
openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj "/CN=claves.example" \
    -keyout "$temporary/hoja.key" -out "$temporary/hoja.csr"
openssl x509 -req -in "$temporary/hoja.csr" -CA "$temporary/ca.pem" -CAkey "$temporary/ca.key" \
    -days 8000 -out "$temporary/hoja.pem"
openssl pkcs12 -export -inkey "$temporary/hoja.key" -in "$temporary/hoja.pem" \
    -certfile "$temporary/ca.pem" -name "Mi clave" -passout "pass:clave ñ" -out moderno.pfx

# Como los hacía Windows hasta hace poco: 3DES y RC2 de 40 bits, con SHA-1.
openssl req -x509 -newkey rsa:2048 -nodes -days 8000 -subj "/CN=antiguo.example" \
    -addext "basicConstraints=critical,CA:FALSE" \
    -keyout "$temporary/antiguo.key" -out "$temporary/antiguo.pem"
openssl pkcs12 -export -legacy -inkey "$temporary/antiguo.key" -in "$temporary/antiguo.pem" \
    -passout pass:clave -out antiguo.pfx

# La firma va al final del programa, con un encabezado de ocho bytes. Solo lleva un certificado.
start=$(($(od -An -tu4 -j 60 -N 4 firmado.bin)))
table=$(($(od -An -tu4 -j $((start + 24 + 112 + 32)) -N 4 firmado.bin)))
tail -c +$((table + 9)) firmado.bin | openssl pkcs7 -inform DER -print_certs |
    openssl x509 -outform DER -out firmante.der
