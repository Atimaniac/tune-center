# Tune Center Screen (Android)

Aplikacja na tablet lub telefon z Androidem 5.0+ (testowana logika na
Androida 7): pokazuje na pełnym ekranie wybrane odczyty z Tune Center
(FPS, 1% low, temperatury, moc, zegary, wentylatory). Łączy się z
komputerem kablem USB przez `adb reverse`, bez Wi-Fi.

## Pierwsze uruchomienie

1. **Tune Center** (komputer): TUNE > OSD > *Drugi ekran* – włącz
   „Udostępniaj odczyty” i „Łącz tablety po USB (ADB)”. Potrzebny jest
   `adb.exe` (Android SDK Platform Tools) – folder `platform-tools` obok
   programu albo w PATH.
2. **Tablet**: Ustawienia > Informacje o tablecie > 7 razy „Numer
   kompilacji”, potem Opcje programisty > **Debugowanie USB**.
3. Podłącz kabel i zezwól na debugowanie w okienku na tablecie
   („Zawsze zezwalaj z tego komputera”).
4. Zainstaluj `TuneCenterScreen.apk` (zezwól na instalację z nieznanych
   źródeł) albo z komputera: `adb install TuneCenterScreen.apk`.

**Przytrzymaj palec na ekranie** (albo dotknij ikony w prawym górnym rogu),
aby otworzyć ustawienia: wybór odczytów, kolejność kafelków, progi kolorów
(żółty / czerwony), liczba kolumn, odświeżanie i port.

## Budowanie

Bez Gradle i Android Studio – wystarczą pakiety Ubuntu / Debian:

```sh
sudo apt install android-sdk-platform-23 aapt dalvik-exchange zipalign apksigner openjdk-17-jdk
./build.sh            # wynik: build/TuneCenterScreen.apk
```

Przy pierwszym budowaniu powstaje klucz podpisu `keystore/` (poza gitem).
Zachowaj go: aktualizację da się zainstalować na starą wersję tylko wtedy,
gdy APK jest podpisany tym samym kluczem (inaczej trzeba najpierw
odinstalować aplikację).

Kod jest w czystej Javie 8 bez lambd i bez bibliotek AndroidX (`dx` nie
obsługuje nowszego kodu bajtowego); API serwera opisuje
`src/companion/server.rs` w Tune Center.
