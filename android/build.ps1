# Buduje podpisany plik APK na Windows - bez Gradle i bez Android Studio
# (odpowiednik build.sh). Wynik: build\TuneCenterScreen.apk
#
# Potrzebne:
#   - JDK 17:  winget install Microsoft.OpenJDK.17
#   - Android SDK (np. %LOCALAPPDATA%\Android\Sdk) z pakietami
#     platforms\android-23 i build-tools\35.0.0 (aapt, d8, zipalign, apksigner)
# Inne miejsca: -Sdk, -BuildTools albo zmienne ANDROID_HOME / JAVA_HOME.
#
# Podpis: klucz z keystore\ (tworzony przy pierwszym budowaniu, poza gitem).
# Aktualizacja aplikacji na tablecie wymaga APK podpisanego tym samym
# kluczem - zachowaj folder keystore\. Inny klucz: -Keystore, haslo: KEY_PASS.
param(
    [string]$Sdk = $(if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { "$env:LOCALAPPDATA\Android\Sdk" }),
    [string]$BuildTools = "35.0.0",
    [string]$Keystore = "keystore\tunecenter-screen.jks"
)
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

if (-not $env:JAVA_HOME) {
    $jdk = Get-ChildItem "$env:ProgramFiles\Microsoft" -Directory -Filter "jdk-17*" -ErrorAction SilentlyContinue |
        Sort-Object Name | Select-Object -Last 1
    if (-not $jdk) { throw "Brak JDK 17. Zainstaluj: winget install Microsoft.OpenJDK.17 (albo ustaw JAVA_HOME)." }
    $env:JAVA_HOME = $jdk.FullName
}
$env:Path = "$env:JAVA_HOME\bin;$env:Path"

$keyPass = if ($env:KEY_PASS) { $env:KEY_PASS } else { "tunecenter" }
$androidJar = Join-Path $Sdk "platforms\android-23\android.jar"
$bt = Join-Path $Sdk "build-tools\$BuildTools"
$aapt = Join-Path $bt "aapt.exe"
$d8 = Join-Path $bt "d8.bat"
$zipalign = Join-Path $bt "zipalign.exe"
$apksigner = Join-Path $bt "apksigner.bat"
foreach ($f in @($androidJar, $aapt, $d8, $zipalign, $apksigner, "$env:JAVA_HOME\bin\javac.exe")) {
    if (-not (Test-Path $f)) { throw "Brak: $f" }
}

function Invoke-Tool([string]$exe, [string[]]$toolArgs) {
    & $exe @toolArgs
    if ($LASTEXITCODE -ne 0) { throw "$(Split-Path $exe -Leaf) nie powiodl sie (kod $LASTEXITCODE)." }
}

$out = "build"
Remove-Item $out -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$out\gen", "$out\classes", "$out\dex" | Out-Null

Write-Host "== zasoby"
Invoke-Tool $aapt @("package", "-f", "-m", "-J", "$out\gen", "-M", "AndroidManifest.xml", "-S", "res", "-I", $androidJar)

Write-Host "== kompilacja Javy"
# Java 8 bez lambd (zgodnie z build.sh, gdzie dx nie obsluguje invokedynamic).
$sources = Get-ChildItem src, "$out\gen" -Recurse -Filter *.java | ForEach-Object { '"' + ($_.FullName -replace '\\', '/') + '"' }
Set-Content "$out\sources.txt" $sources -Encoding Ascii
Invoke-Tool "$env:JAVA_HOME\bin\javac.exe" @("-source", "8", "-target", "8", "-Xlint:-options", "-encoding", "UTF-8",
    "-bootclasspath", $androidJar, "-d", "$out\classes", "@$out\sources.txt")

Write-Host "== dex"
Invoke-Tool "$env:JAVA_HOME\bin\jar.exe" @("cf", "$out\classes.jar", "-C", "$out\classes", ".")
Invoke-Tool $d8 @("--release", "--min-api", "21", "--lib", $androidJar, "--output", "$out\dex", "$out\classes.jar")

Write-Host "== pakowanie"
# resources.arsc bez kompresji: Android 11+ wymaga tego od aplikacji z targetSdk 30+.
Invoke-Tool $aapt @("package", "-f", "-0", "arsc", "-M", "AndroidManifest.xml", "-S", "res", "-I", $androidJar, "-F", "$out\unsigned.apk")
Push-Location "$out\dex"
try { Invoke-Tool $aapt @("add", "-f", "..\unsigned.apk", "classes.dex") | Out-Null } finally { Pop-Location }
Invoke-Tool $zipalign @("-f", "4", "$out\unsigned.apk", "$out\aligned.apk")

if (-not (Test-Path $Keystore)) {
    Write-Host "== nowy klucz podpisu: $Keystore"
    New-Item -ItemType Directory -Force (Split-Path $Keystore) | Out-Null
    Invoke-Tool "$env:JAVA_HOME\bin\keytool.exe" @("-genkeypair", "-keystore", $Keystore, "-alias", "tunecenter",
        "-keyalg", "RSA", "-keysize", "2048", "-validity", "10000", "-storepass", $keyPass, "-keypass", $keyPass,
        "-dname", "CN=Tune Center Screen") | Out-Null
}

Write-Host "== podpis"
Invoke-Tool $apksigner @("sign", "--ks", $Keystore, "--ks-key-alias", "tunecenter", "--ks-pass", "pass:$keyPass",
    "--key-pass", "pass:$keyPass", "--out", "$out\TuneCenterScreen.apk", "$out\aligned.apk")
Invoke-Tool $apksigner @("verify", "$out\TuneCenterScreen.apk")

$size = [math]::Round((Get-Item "$out\TuneCenterScreen.apk").Length / 1KB)
Write-Host "Gotowe: $out\TuneCenterScreen.apk ($size KB)"
