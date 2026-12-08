#!/usr/bin/env bash
# Buduje podpisany plik APK bez Gradle i bez Android Studio.
# Potrzebne (Ubuntu / Debian):
#   sudo apt install android-sdk-platform-23 aapt dalvik-exchange zipalign apksigner openjdk-17-jdk
# Wynik: build/TuneCenterScreen.apk
#
# Podpis: klucz z keystore/ (tworzony przy pierwszym budowaniu, poza gitem).
# Aktualizacja aplikacji na tablecie wymaga APK podpisanego tym samym
# kluczem - zachowaj folder keystore/. Inne miejsce: KEYSTORE=... ./build.sh
set -euo pipefail
cd "$(dirname "$0")"

ANDROID_JAR=${ANDROID_JAR:-/usr/lib/android-sdk/platforms/android-23/android.jar}
DX=${DX:-$(command -v dx || command -v dalvik-exchange || true)}
KEYSTORE=${KEYSTORE:-keystore/tunecenter-screen.jks}
KEY_PASS=${KEY_PASS:-tunecenter}
OUT=build

for tool in aapt javac zipalign apksigner keytool; do
    command -v "$tool" >/dev/null || { echo "Brak programu: $tool" >&2; exit 1; }
done
[ -f "$ANDROID_JAR" ] || { echo "Brak $ANDROID_JAR (pakiet android-sdk-platform-23)" >&2; exit 1; }
[ -n "$DX" ] || { echo "Brak dx (pakiet dalvik-exchange)" >&2; exit 1; }

rm -rf "$OUT"
mkdir -p "$OUT/gen" "$OUT/classes"

echo "== zasoby"
aapt package -f -m -J "$OUT/gen" -M AndroidManifest.xml -S res -I "$ANDROID_JAR"

echo "== kompilacja Javy"
# Java 8 bez lambd: dx nie obsługuje invokedynamic poniżej Androida 8.
javac -source 8 -target 8 -Xlint:-options -encoding UTF-8 \
    -bootclasspath "$ANDROID_JAR" -d "$OUT/classes" \
    $(find src "$OUT/gen" -name '*.java')

echo "== dex"
"$DX" --dex --min-sdk-version=21 --output="$OUT/classes.dex" "$OUT/classes"

echo "== pakowanie"
aapt package -f -M AndroidManifest.xml -S res -I "$ANDROID_JAR" -F "$OUT/unsigned.apk"
(cd "$OUT" && aapt add -f unsigned.apk classes.dex >/dev/null)
zipalign -f 4 "$OUT/unsigned.apk" "$OUT/aligned.apk"

if [ ! -f "$KEYSTORE" ]; then
    echo "== nowy klucz podpisu: $KEYSTORE"
    mkdir -p "$(dirname "$KEYSTORE")"
    keytool -genkeypair -keystore "$KEYSTORE" -alias tunecenter -keyalg RSA -keysize 2048 \
        -validity 10000 -storepass "$KEY_PASS" -keypass "$KEY_PASS" \
        -dname "CN=Tune Center Screen" >/dev/null 2>&1
fi

echo "== podpis"
apksigner sign --ks "$KEYSTORE" --ks-key-alias tunecenter --ks-pass "pass:$KEY_PASS" --key-pass "pass:$KEY_PASS" \
    --out "$OUT/TuneCenterScreen.apk" "$OUT/aligned.apk"
apksigner verify "$OUT/TuneCenterScreen.apk"
echo "Gotowe: $OUT/TuneCenterScreen.apk ($(du -h "$OUT/TuneCenterScreen.apk" | cut -f1))"
