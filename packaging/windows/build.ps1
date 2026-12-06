# Construit discogre.exe pour Windows (MSVC) et y joint les DLL libdvdread/libdvdcss.
# Prérequis : Rust (MSVC), vcpkg (VCPKG_ROOT ou -VcpkgRoot) avec
#   vcpkg install libdvdread:x64-windows
# Résultat : target\release\discogre.exe + dvdread-8.dll + dvdcss-2.dll
param([string]$VcpkgRoot = $env:VCPKG_ROOT)
if (-not $VcpkgRoot) { throw "Indiquez la racine de vcpkg : VCPKG_ROOT ou -VcpkgRoot" }
# Pas de 'Stop' : PowerShell 5.1 traiterait les avertissements de cargo (stderr) comme fatals.
$root = Resolve-Path "$PSScriptRoot\..\.."
$bin = Join-Path $VcpkgRoot 'installed\x64-windows\bin'
if (-not (Test-Path "$bin\dvdread-8.dll")) {
    throw "libdvdread absente : lancez `"$VcpkgRoot\vcpkg.exe install libdvdread:x64-windows`""
}
$env:VCPKG_ROOT = $VcpkgRoot
$env:VCPKGRS_DYNAMIC = '1'
Push-Location $root
try {
    cargo build --release --locked --package discogre
    if ($LASTEXITCODE -ne 0) { throw "échec de cargo build" }
    Copy-Item "$bin\dvdread-8.dll", "$bin\dvdcss-2.dll" target\release\ -ErrorAction Stop
    & target\release\discogre.exe --version
} finally {
    Pop-Location
}
