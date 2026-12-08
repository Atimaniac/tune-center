# Tune Center Screen (Android)

Aplikacja na tablet lub telefon z Androidem 5.0+: pokazuje na pełnym
ekranie wybrane odczyty z Tune Center (FPS, 1% low, temperatury, moc,
zegary, wentylatory). Łączy się z komputerem przez **Wi-Fi** (sieć
lokalna, kod dostępu) albo kablem USB przez `adb reverse`.

## Pierwsze uruchomienie (Wi-Fi)

1. **Tune Center** (komputer): TUNE > OSD > *Drugi ekran* – włącz
   „Udostępniaj odczyty” i „Przez Wi-Fi”. Kliknij „Zezwól w zaporze
   Windows” (program uruchomiony jako administrator). Program pokazuje
   nazwę i adres komputera oraz 6-cyfrowy **kod dostępu**.
2. Zainstaluj `TuneCenterScreen.apk` na tablecie (zezwól na instalację
   z nieznanych źródeł).
3. Uruchom aplikację: sama szuka komputerów w sieci. Wybierz komputer
   i wpisz kod. Tablet i komputer muszą być w tej samej sieci.

Przez USB: w Tune Center „Przez kabel USB (ADB)” (potrzebny `adb.exe`
i debugowanie USB na tablecie), w aplikacji przycisk „Kabel USB”.

**Przytrzymaj palec na ekranie** (albo dotknij ikony w prawym górnym rogu),
aby otworzyć ustawienia: wybór odczytów, kolejność kafelków, progi kolorów
(żółty / czerwony), liczba kolumn, odświeżanie i port.

## Budowanie

Bez Gradle i Android Studio – wystarczą pakiety Ubuntu / Debian:

```sh
sudo apt install android-sdk-platform-23 aapt dalvik-exchange zipalign apksigner openjdk-17-jdk
./build.sh            # wynik: build/TuneCenterScreen.apk
```

Na Windows – JDK 17 (`winget install Microsoft.OpenJDK.17`) i Android SDK
(`%LOCALAPPDATA%\Android\Sdk`) z pakietami `platforms\android-23` i
`build-tools\35.0.0`:

```powershell
.\build.ps1           # wynik: build\TuneCenterScreen.apk
```

Przy pierwszym budowaniu powstaje klucz podpisu `keystore/` (poza gitem).
Zachowaj go: aktualizację da się zainstalować na starą wersję tylko wtedy,
gdy APK jest podpisany tym samym kluczem (inaczej trzeba najpierw
odinstalować aplikację).

Kod jest w czystej Javie 8 bez lambd i bez bibliotek AndroidX (`dx` nie
obsługuje nowszego kodu bajtowego); API serwera opisuje
`src/companion/server.rs` w Tune Center.
