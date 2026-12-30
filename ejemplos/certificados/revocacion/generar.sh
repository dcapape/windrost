#!/bin/sh
# Genera los certificados y las listas con los que `revocacion.exe` prueba si `crypt32.dll` se
# entera de que un certificado se ha retirado. Las claves privadas se borran al acabar, así que
# para añadir uno hay que generarlos todos otra vez. Necesita OpenSSL 3.
#
# Las listas las sirve el propio programa, en el puerto que dicen los certificados.
set -e
cd "$(dirname "$0")"
FOLDER=$(mktemp -d)
WHO=raiz
export FOLDER WHO
trap 'rm -rf "$FOLDER"' EXIT
FROM=20250101000000Z
TO=20491231235959Z

points() {
    echo "[$1]"
    echo "crlDistributionPoints = URI:http://127.0.0.1:$2"
}
{
    cat <<'FIN'
[ca]
default_ca = main
[main]
new_certs_dir = $ENV::FOLDER
database = $ENV::FOLDER/$ENV::WHO.txt
crlnumber = $ENV::FOLDER/$ENV::WHO.num
default_md = sha256
policy = any
unique_subject = no
rand_serial = yes
crl_extensions = list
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
crlDistributionPoints = URI:http://127.0.0.1:18099/raiz.crl
[list]
authorityKeyIdentifier = keyid
[list_part]
authorityKeyIdentifier = keyid
issuingDistributionPoint = critical, @part
[part]
fullname = URI:http://127.0.0.1:18099/parte.crl
[none]
subjectAltName = DNS:bueno.example
FIN
    points usual 18099/intermedio.crl
    points forged 18099/falsa.crl
    points old 18099/vieja.crl
    points missing 18099/no-esta.crl
    points closed 18098/intermedio.crl
    points part_own 18099/parte.crl
    points part_other 18099/parte-de-otro.crl
} > "$FOLDER/ca.cnf"

# archivo | nombre | firmado por | extensiones
issue() {
    openssl ecparam -name prime256v1 -genkey -noout -out "$FOLDER/$1.key"
    openssl req -new -config "$FOLDER/ca.cnf" -key "$FOLDER/$1.key" -subj "/CN=$2" \
        -out "$FOLDER/$1.csr"
    if [ "$1" = "$3" ]; then issuer="-selfsign"; else issuer="-cert $FOLDER/$3.pem"; fi
    WHO=$3 openssl ca -batch -notext -config "$FOLDER/ca.cnf" -in "$FOLDER/$1.csr" \
        -keyfile "$FOLDER/$3.key" $issuer -extensions "$4" -startdate $FROM -enddate $TO \
        -out "$FOLDER/$1.pem" 2> "$FOLDER/salida.txt" || { cat "$FOLDER/salida.txt"; exit 1; }
    openssl x509 -in "$FOLDER/$1.pem" -outform DER -out "$1.der"
}
# lista | quién la firma | con qué clave | extensiones | hasta
list() {
    WHO=$2 openssl ca -config "$FOLDER/ca.cnf" -gencrl -keyfile "$FOLDER/$3.key" \
        -cert "$FOLDER/$3.pem" -crlexts "$4" -crl_lastupdate $FROM -crl_nextupdate "$5" \
        -out "$FOLDER/$1.lista" 2> "$FOLDER/salida.txt" || { cat "$FOLDER/salida.txt"; exit 1; }
    openssl crl -in "$FOLDER/$1.lista" -outform DER -out "$1.crl"
}
revoke() {
    WHO=$2 openssl ca -config "$FOLDER/ca.cnf" -keyfile "$FOLDER/$2.key" \
        -cert "$FOLDER/$2.pem" -revoke "$FOLDER/$1.pem" -crl_reason keyCompromise 2> /dev/null
}

for who in raiz intermedio retirado impostor; do
    : > "$FOLDER/$who.txt"
    echo 01 > "$FOLDER/$who.num"
done
issue raiz "mi-os raiz de revocacion" raiz root
issue intermedio "mi-os intermedio de revocacion" raiz middle
issue retirado "mi-os intermedio retirado" raiz middle
# Se llama igual que el intermedio, pero no es él.
issue impostor "mi-os intermedio de revocacion" impostor root
rm impostor.der
issue bueno bueno.example intermedio usual
issue revocado bueno.example intermedio usual
issue sin-lista bueno.example intermedio none
issue lista-falsa bueno.example intermedio forged
issue lista-vieja bueno.example intermedio old
issue lista-perdida bueno.example intermedio missing
issue sin-servidor bueno.example intermedio closed
issue parte bueno.example intermedio part_own
issue otra-parte bueno.example intermedio part_other
issue de-retirado bueno.example retirado usual
revoke revocado intermedio
revoke lista-falsa intermedio
revoke retirado raiz
list raiz raiz raiz list $TO
list intermedio intermedio intermedio list $TO
list vieja intermedio intermedio list 20250201000000Z
list parte intermedio intermedio list_part $TO
list falsa impostor impostor list $TO
