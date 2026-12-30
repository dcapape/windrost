#!/bin/sh
# Genera, con las claves de `antiguo.pfx` y `moderno.pfx`, los mensajes de `mensajes/` que abre
# `signed_messages.exe`, y `p521.pfx`. Así se prueba con lo que escribe otro programa. Necesita
# OpenSSL.
set -e
cd "$(dirname "$0")"
temporary=$(mktemp -d)
trap 'rm -rf "$temporary"' EXIT
export MSYS_NO_PATHCONV=1

openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-521 -nodes -days 8000 -sha512 \
    -subj "/CN=p521.example" -addext "basicConstraints=critical,CA:FALSE" \
    -keyout "$temporary/p521.key" -out "$temporary/p521.pem"
openssl pkcs12 -export -inkey "$temporary/p521.key" -in "$temporary/p521.pem" \
    -passout pass:clave -out p521.pfx
openssl pkcs12 -legacy -in antiguo.pfx -passin pass:clave -nokeys -clcerts -out "$temporary/rsa.pem"
openssl pkcs12 -in moderno.pfx -passin "pass:clave ñ" -nokeys -clcerts -out "$temporary/p256.pem"

openssl req -x509 -newkey rsa:2048 -nodes -days 8000 -subj "/CN=otra.example" \
    -keyout "$temporary/otra.key" -out "$temporary/otra.pem"

printf 'Lo ha escrito OpenSSL.' > "$temporary/texto"
encrypt() {
    output=$1
    shift
    openssl cms -encrypt -binary -in "$temporary/texto" -outform DER -out "mensajes/$output" "$@"
}
encrypt rsa.p7m -aes-256-cbc -recip "$temporary/rsa.pem"
# Sin decir cuánto ocupa cada cosa, como hace quien escribe según lee.
encrypt rsa-por-partes.p7m -stream -des3 -recip "$temporary/rsa.pem"
encrypt rsa-oaep.p7m -aes-128-cbc -recip "$temporary/rsa.pem" \
    -keyopt rsa_padding_mode:oaep -keyopt rsa_oaep_md:sha256
encrypt p256.p7m -aes-256-cbc -recip "$temporary/p256.pem" -keyopt ecdh_kdf_md:sha256
# Para dos, y cada uno reconocido por su clave.
encrypt dos.p7m -aes-256-cbc -keyid -recip "$temporary/otra.pem" -recip "$temporary/p521.pem" \
    -keyopt ecdh_kdf_md:sha512
openssl cms -sign -binary -nodetach -stream -in "$temporary/texto" -outform DER -md sha512 \
    -signer "$temporary/p521.pem" -inkey "$temporary/p521.key" -out mensajes/firmado.p7m
