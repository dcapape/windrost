# Crea `firmado.bin`: `hola-nt.exe` firmado con un certificado propio que solo existe
# mientras dura esto. No toca los almacenes de certificados de Windows.
# Uso: pwsh -NoProfile firmar.ps1 <hola-nt.exe>
param([Parameter(Mandatory)][string]$Programa)
$ErrorActionPreference = 'Stop'
$destino = Join-Path $PSScriptRoot 'firmado.bin'
$temporal = Join-Path ([IO.Path]::GetTempPath()) "firmar-$PID.exe"

$clave = [Security.Cryptography.RSA]::Create(2048)
$nombre = 'CN="Pruebas, de mi-os", OU=Firmas, O=mi-os, C=ES'
$peticion = [Security.Cryptography.X509Certificates.CertificateRequest]::new(
    $nombre, $clave, [Security.Cryptography.HashAlgorithmName]::SHA256,
    [Security.Cryptography.RSASignaturePadding]::Pkcs1)
$usos = [Security.Cryptography.OidCollection]::new()
$null = $usos.Add([Security.Cryptography.Oid]::new('1.3.6.1.5.5.7.3.3'))
$otros = [Security.Cryptography.X509Certificates.SubjectAlternativeNameBuilder]::new()
$otros.AddEmailAddress('pruebas@ejemplo.test')
$otros.AddDnsName('ejemplo.test')
$otros.AddUri('https://ejemplo.test/firmas')
$extensiones = $peticion.CertificateExtensions
$extensiones.Add([Security.Cryptography.X509Certificates.X509EnhancedKeyUsageExtension]::new($usos, $false))
$extensiones.Add([Security.Cryptography.X509Certificates.X509SubjectKeyIdentifierExtension]::new($peticion.PublicKey, $false))
$extensiones.Add($otros.Build())
$certificado = $peticion.CreateSelfSigned(
    [DateTimeOffset]'2026-01-01T00:00:00Z', [DateTimeOffset]'2046-01-01T00:00:00Z')

try {
    Copy-Item $Programa $temporal
    $firma = Set-AuthenticodeSignature $temporal $certificado -HashAlgorithm SHA256
    "$($firma.Status): $($firma.StatusMessage)"
    Copy-Item $temporal $destino
} finally {
    Remove-Item $temporal -ErrorAction Ignore
}
