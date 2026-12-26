#!/bin/sh
# Genera los certificados con los que `certificados.exe` prueba `crypt32.dll`. Las
# claves privadas se borran al acabar: no se pueden firmar más con estas raíces, y para
# añadir uno hay que generarlos todos otra vez. Necesita OpenSSL.
#
# `web-*.der` no salen de aquí: son los que mandaba https://www.rust-lang.org en
# diciembre de 2026, y sirven para probar las raíces públicas.
set -e
cd "$(dirname "$0")"
temporary=$(mktemp -d)
trap 'rm -rf "$temporary"' EXIT
# Git Bash cambiaría «/CN=…» por una ruta.
export MSYS_NO_PATHCONV=1

cat > "$temporary/ca.cnf" <<'FIN'
[ca]
default_ca = main
[main]
database = $ENV::FOLDER/index.txt
serial = $ENV::FOLDER/serial
new_certs_dir = $ENV::FOLDER
default_md = sha256
policy = any
unique_subject = no
[any]
commonName = supplied
[req]
distinguished_name = name
[name]
[root]
basicConstraints = critical, CA:TRUE
keyUsage = critical, keyCertSign, cRLSign
subjectKeyIdentifier = hash
[middle]
basicConstraints = critical, CA:TRUE, pathlen:0
keyUsage = critical, keyCertSign, cRLSign
subjectKeyIdentifier = hash
authorityKeyIdentifier = keyid
[server]
basicConstraints = critical, CA:FALSE
extendedKeyUsage = serverAuth
subjectAltName = DNS:bueno.example, DNS:*.comodin.example, IP:192.0.2.7
subjectKeyIdentifier = hash
authorityKeyIdentifier = keyid
[client]
basicConstraints = critical, CA:FALSE
extendedKeyUsage = clientAuth
subjectAltName = DNS:bueno.example
subjectKeyIdentifier = hash
authorityKeyIdentifier = keyid
FIN
FOLDER=$(cygpath -m "$temporary" 2>/dev/null || echo "$temporary")
export FOLDER
: > "$FOLDER/index.txt"
openssl rand -hex 16 > "$FOLDER/serial"

# archivo | nombre | firmado por | extensiones | desde | hasta
issue() {
    openssl ecparam -name prime256v1 -genkey -noout -out "$FOLDER/$1.key"
    openssl req -new -config "$FOLDER/ca.cnf" -key "$FOLDER/$1.key" -subj "/CN=$2" \
        -out "$FOLDER/$1.csr"
    if [ "$1" = "$3" ]; then
        issuer="-selfsign"
    else
        issuer="-cert $FOLDER/$3.pem"
    fi
    openssl ca -batch -notext -config "$FOLDER/ca.cnf" -in "$FOLDER/$1.csr" \
        -keyfile "$FOLDER/$3.key" $issuer -extensions "$4" -startdate "$5" -enddate "$6" \
        -out "$FOLDER/$1.pem" 2> "$FOLDER/salida.txt" || { cat "$FOLDER/salida.txt"; exit 1; }
    openssl x509 -in "$FOLDER/$1.pem" -outform DER -out "$1.der"
}

issue raiz "mi-os raiz de prueba" raiz root 20200101000000Z 20491231235959Z
issue intermedio "mi-os intermedio de prueba" raiz middle 20200101000000Z 20491231235959Z
issue bueno bueno.example intermedio server 20250101000000Z 20491231235959Z
issue caducado bueno.example intermedio server 20210101000000Z 20220101000000Z
issue cliente bueno.example intermedio client 20250101000000Z 20491231235959Z
# Firmado por uno que no puede firmar.
issue sin-permiso bueno.example bueno server 20250101000000Z 20491231235959Z
# Firmados por ellos mismos.
issue propio bueno.example propio server 20250101000000Z 20491231235959Z
issue propio-ca bueno.example propio-ca root 20250101000000Z 20491231235959Z
