# Buduje program (build.ps1), a potem wersje przenosna (portable):
#   portable-output\TuneCenter-Portable.zip
# Archiwum zawiera folder TuneCenter\ z zawartoscia dist\ i plikiem
# portable.txt - po nim program rozpoznaje wersje przenosna (aktualizuje sie
# z archiwum ZIP zamiast instalatorem). Ustawienia sa zapisywane w tym samym
# folderze, wiec program mozna nosic np. na pendrive.
#
# Archiwum trzeba dolaczyc do wydania na GitHubie razem z instalatorem -
# nazwa musi konczyc sie na "Portable.zip", inaczej wersja przenosna nie
# znajdzie aktualizacji.
#
# -NoBuild: tylko pakowanie gotowego dist\ (np. po build-installer.ps1).
param([switch]$NoBuild)
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

if (-not $NoBuild) {
    & "$PSScriptRoot\build.ps1"
}
if (-not (Test-Path "dist\tunecenter.exe")) {
    throw "Brak dist\tunecenter.exe - najpierw uruchom build.ps1."
}

Write-Host "== Wersja przenosna (portable) =="
$out = "portable-output"
$stage = Join-Path $out "TuneCenter"
$zip = Join-Path $out "TuneCenter-Portable.zip"
Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item $zip -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $stage | Out-Null

# Te same wykluczenia co w instalatorze: wlasne ustawienia, profile i pliki
# debugowania z dist\ nie trafiaja do archiwum.
$userFiles = @("*.pdb", "*crash*.log", "*.json", "*.pending", "default-language.txt",
    "tunecenter-diagnostics*.txt", "*.old")
Copy-Item dist\* $stage -Recurse -Force -Exclude $userFiles
Get-ChildItem $stage -Recurse -File -Include $userFiles | Remove-Item -Force
Remove-Item (Join-Path $stage "TuneMark") -Recurse -Force -ErrorAction SilentlyContinue

$marker = @"
Tune Center - wersja przenosna (portable) / portable version

PL: Ten plik oznacza wersje przenosna. Ustawienia i profile sa zapisywane
w tym folderze. Program aktualizuje sie z archiwum ZIP (przycisk UPDATE).
Opcjonalny sterownik PawnIO (temperatury i moc procesora, wentylatory plyty,
zakladka CPU) trzeba zainstalowac osobno: https://pawnio.eu
lub: winget install namazso.PawnIO

EN: This file marks the portable version. Settings and profiles are saved
in this folder. The program updates itself from the ZIP archive (UPDATE
button). The optional PawnIO driver (CPU temperature and power, motherboard
fans, CPU tab) has to be installed separately: https://pawnio.eu
or: winget install namazso.PawnIO
"@
Set-Content (Join-Path $stage "portable.txt") $marker -Encoding UTF8

# tar.exe z Windows zapisuje ZIP ze sciezkami "/" (Compress-Archive z
# PowerShell 5.1 uzywa "\", czego nie rozumieja inne programy).
$tar = Join-Path $env:SystemRoot "System32\tar.exe"
& $tar -a -c -f $zip -C $out TuneCenter
if ($LASTEXITCODE -ne 0) { throw "Tworzenie archiwum nie powiodlo sie (kod $LASTEXITCODE)." }

Write-Host ""
Write-Host "Gotowe: $zip"
