# Tune Center

*English: [README.md](README.md)*

## Pomiar: Tune Center wobec ustawień Windows

Test A/B w Tune Mark (tryb procesorowy): 1 przebieg rozgrzewkowy, potem po 2 przebiegi naprzemiennie dla każdego wariantu (Intel Core i7-13850HX, GeForce RTX 5070, Tune Center 0.74).

```text
+---------------------------------+-----------+-----------+--------------+
| Metric                          | A: Tune   | B: Windows| Difference   |
|                                 | Center    | defaults  | (A vs B)     |
+---------------------------------+-----------+-----------+--------------+
| Latency                         |   4.40 ms |   7.59 ms | -42% (clear) |
| Smoothness (frame-time jitter)  |   1.05 ms |   1.14 ms |  -8% (clear) |
| DPC/ISR over 0.25 ms (count)    |     4,183 |     5,359 | -22% (clear) |
| DPC/ISR total time              |  1,518 ms |  2,019 ms | -25% (clear) |
+---------------------------------+-----------+-----------+--------------+
```

A = ustawienia Tune Center + Intel Power Plan bez parkowania rdzeni E. B = ustawienia Windows (plan Zrównoważony, ustawienia sprzed Tune Center). W każdym wierszu mniej = lepiej; „clear” = różnica większa niż próg i niż rozrzut między przebiegami.

## Pomiar: priorytet GPU dla programów w tle podczas gry

**Co to robi.** Gdy działa wykryta gra, Tune Center nadaje wszystkim programom w tle najniższy priorytet karty graficznej w harmonogramie GPU systemu Windows (udokumentowane wywołanie `D3DKMTSetProcessSchedulingPriorityClass`). Gra dostaje wtedy kartę jako pierwsza, ilekroć chce jej coś innego: przeglądarka z filmem, animowana tapeta, launcher, okno komunikatora. Nic nie jest wstrzykiwane ani zamykane; programy działają dalej, tylko czekają na kartę. Po zamknięciu gry każdy priorytet wraca do poprzedniej wartości.

- **Gdzie:** TUNE > Power plan, karta GPU Power Plan, „Daj grze pierwszeństwo na karcie przed programami w tle”.
- **Wymaga:** włączonego sprzętowo przyspieszonego planowania GPU (HAGS); strona mówi o tym, gdy jest wyłączone.
- **Nie rusza:** samego Windows, powłoki, dźwięku oraz programów nagrywających i nakładek (OBS, nakładka NVIDIA, Game Bar, RTSS, Steam), które z niższym priorytetem gubiłyby klatki.

Test A/B w Tune Mark 1.3 i Tune Center 0.75.9: 1 przebieg rozgrzewkowy, potem po 2 przebiegi naprzemiennie dla każdego wariantu. W obu wariantach w tle działało to samo obciążenie (8 wątków procesora i praca na karcie graficznej w rytmie 4 ms pracy, 4 ms przerwy).

**Ogranicza karta, 2560×1440**

```text
+---------------------------------+-----------+-----------+--------------+
| Metric                          | A: off    | B: on     | Difference   |
+---------------------------------+-----------+-----------+--------------+
| Tune Mark score                 |     2,465 |     3,575 | +45% (clear) |
| Average FPS                     |      27.1 |      39.1 | +45% (clear) |
| 1% low                          |  17.4 FPS |  25.6 FPS | +47% (clear) |
| Smoothness (frame-time jitter)  |   2.84 ms |   1.32 ms | -53% (clear) |
| Latency                         |   16.4 ms |    8.9 ms | -46% (clear) |
| Hitches                         |       197 |       111 | -44% (clear) |
+---------------------------------+-----------+-----------+--------------+
```

**Okno 640×360, najlepsza konfiguracja (ustawienia Tune Center + Intel Power Plan)**

```text
+---------------------------------+-----------+-----------+--------------+
| Metric                          | A: off    | B: on     | Difference   |
+---------------------------------+-----------+-----------+--------------+
| Tune Mark score                 |     7,166 |     9,606 | +34% (clear) |
| Average FPS                     |      78.2 |     106.2 | +36% (clear) |
| 1% low                          |  51.9 FPS |  65.7 FPS | +27% (clear) |
| Smoothness (frame-time jitter)  |   2.37 ms |   1.36 ms | -43% (clear) |
| Latency                         |   5.23 ms |   6.01 ms | +15% (clear) |
+---------------------------------+-----------+-----------+--------------+
```

Pierwszy pomiar tej funkcji (Tune Center 0.75.0) dał +44,9% i +34,3%, więc wynik się powtarza. Zysk istnieje tylko wtedy, gdy coś w tle obciąża kartę graficzną; przy bezczynnym tle nie ma czego odzyskiwać. W przebiegu w oknie 640×360 opóźnienie z włączoną funkcją jest o 0,8 ms wyższe, a benchmark rysuje wtedy o 36% więcej klatek.

Jedno okno z ośmioma zakładkami (Windows 10/11, 64-bit). Zakładki
przełącza się przyciskami w nagłówku, obok logo:

- **NVIDIA** - karta graficzna w podzakładkach:
  - **Overclock** - zegary kart Nvidia GTX/RTX i AMD Radeon oraz krzywa
    zegar rdzenia / napięcie dla kart Nvidia (dawny NVCurve, wcześniej
    zakładka GPU),
  - odpowiednik panelu sterowania Nvidia: ustawienia 3D (globalne i dla
    programów), tryb ekranu, kolor i HDR, G-SYNC,
  - kompilacja shaderów gier z góry (Shader compilation),
  - z kartą AMD zakładka nazywa się RADEON (ustawienia 3D, FSR, FreeSync),
    z grafiką Intel - INTEL (ustawienia 3D, ARC SYNC, ekran; starsze grafiki
    Intel dostają podstawowy panel z ustawieniami Windows). Bez karty Nvidia
    i AMD podzakładka Overclock jest ukryta.
- **CPU** - Intel: limity mocy, offsety napięcia, Core IccMax i mnożniki turbo,
  zapisywane jako profile (jeden może być stosowany przy starcie Windows);
  AMD Ryzen: Curve Optimizer dla każdego rdzenia i limity PBO.
- **FAN** - sterowanie wentylatorami płyty głównej: ręcznie lub krzywą
  zależną od temperatury, z profilami, także automatycznie dla gier
  (dawny FanCtl).
- **SENSORS** - najważniejsze temperatury z wykresami z ostatnich 2 minut.
- **POWER** - aktualny pobór mocy procesora i karty graficznej, suma
  oraz licznik energii zużytej w bieżącej sesji; rozładowująca się bateria
  laptopa pokazuje pobór całego komputera.
- **TUNE** - ustawienia Windows wpływające na opóźnienia i DPC (z kopią
  oryginalnych wartości i przywracaniem), naprawa po programach do
  "optymalizacji", Stutter (czasy DPC i ISR sterowników), pomiar FPS z
  1% low, wykresem czasu klatek i przyczynami zacięć, Fast Load (gry w
  pamięci RAM, gotowość do DirectStorage), plan zasilania przełączany dla
  gier oraz OSD - własna nakładka w grze (FPS, 1% low, zacięcia, odczyty
  karty i procesora, używany DLSS) włączana skrótem klawiszowym, bez
  wstrzykiwania czegokolwiek do gry.
- **RGB** - podświetlenie RAM, taśm Skydimo, urządzeń Logitech G, kart
  NVIDIA, ASUS Aura, Gigabyte RGB Fusion 2, Corsair i MSI
  Mystic Light: jeden kolor, wyłączenie albo efekt urządzenia.
- **BENCH** ("Tune Mark") - test wydajności procesora w stylu CPU-Z i test
  stabilności karty graficznej.
- **OPTIONS** - uruchamianie z Windows, minimalizowanie do zasobnika
  i motyw wyglądu: Tune (z opcją jasnego), Neon Green, Neon City (miasto nocą
  z postacią w nagłówku i ulicą na dole okna) i Crimson.
- **ABOUT** - wersja programu, opis, autor, odnośnik do GitHuba, nota
  licencyjna i użyte składniki.

Stan połączenia z czujnikami ("Czujniki: połączono") jest na pasku na
samym dole okna. W dalszej części opisu sekcje noszą polskie nazwy:
"Karta graficzna" to NVIDIA > Overclock, "Procesor" - CPU, "Wentylatory" - FAN,
"Czujniki" - SENSORS.

Interfejs i logika są w Rust (egui). Czujniki procesora, pamięci i płyty
głównej (układy Super I/O Nuvoton, ITE i Fintek) oraz wentylatory płyty
obsługuje sam program przez sterownik PawnIO - bez procesu w tle i bez .NET.
Na około 300 modelach płyt ASUS, Gigabyte, MSI, ASRock, Biostar i EVGA
czujniki i wentylatory mają nazwy dopasowane do płyty (np. "VRM MOS",
"CPU Fan" zamiast "Temperature #3", "Fan #1").
Kartę graficzną obsługują bezpośrednio biblioteki sterowników: `nvapi64.dll`
i `nvml.dll` (Nvidia), `amdadlx64.dll` (AMD, ADLX) i Intel IGCL.

## Czego nie znajdziesz gdzie indziej

Większość programów do strojenia zmienia ustawienia i zostawia Cię z
pytaniem, czy to coś dało. Tune Center **mierzy** - a części jego funkcji
nie ma żaden znany nam darmowy program:

- **Test ustawień na prawdziwym benchmarku** - wybierasz ustawienia ze strony
  System, a program 4 razy uruchamia Tune Mark (bez zmiany, ze zmianą, bez,
  ze zmianą) i w tle mierzy klatki, 1% low, opóźnienie, reakcję systemu, DPC
  sterowników i pobór karty. Zmiana liczy się dopiero, gdy przekracza próg
  i rozrzut między przebiegami; potem wszystko wraca do stanu sprzed testu.
- **Auto Tune z werdyktem przed/po** - sam przegląda komputer, przy każdej
  zmianie mówi, co da i co kosztuje, stosuje zaznaczone z kopią oryginałów
  i porównuje Twoje pomiary FPS sprzed zmian i po nich.
- **Automatyczne szukanie undervoltu karty** - najniższe napięcie i najwyższy
  zegar, który karta przy nim faktycznie utrzymuje, sprawdzone benchmarkiem
  i dziennikiem błędów sterownika - najlepsza wydajność na wat.
- **Resizable BAR dla pojedynczej gry** - włączany w profilu sterownika,
  z różnicą FPS zmierzoną przed i po.
- **Od myszy do ekranu, szarpanie i co ogranicza FPS** (strona FPS) - także w
  grach bez NVIDIA Reflex: czas od odczytu myszy przez Windows do klatki na
  ekranie, różnica między krokiem ruchu w grze a krokiem na ekranie oraz
  podział czasu na ograniczenie przez kartę, procesor i limit FPS.
- **Tło i Wi-Fi na czas gry** (strona System, domyślnie wyłączone) - niski priorytet
  dysku i pamięci dla programów w tle (zmierzone przy zajętym dysku: odczyt 64 KB 5,3 ms ->
  0,37 ms) oraz Wi-Fi bez szukania innych sieci. Po grze wszystko wraca.
- **Gry spowolnione przez Windows** - Naprawa znajduje gry, którym system po
  kilku awariach na stałe włączył wolniejszą pamięć (Fault Tolerant Heap),
  i kilkanaście kolejnych szkodliwych pozostałości po programach do
  "optymalizacji". Sprawdza też ustawienia zapisane dla pojedynczych gier: gra
  wymuszona na karcie oszczędzającej energię, wyłączona optymalizacja gier w
  oknie (Windows 11), wyłączone optymalizacje pełnego ekranu i tryby zgodności
  (np. Windows 7) - naprawa usuwa tylko tę jedną opcję, z kopią zapasową.
- **Testy sprzętu** (TUNE) - prawdziwa częstotliwość myszy i zgubione raporty,
  opóźnienie internetu pod obciążeniem (serwery Cloudflare, do 360 MB w każdą
  stronę, tylko po kliknięciu Start), szukanie błędów pamięci karty po
  podkręceniu i procesor sprawdzany rdzeń po rdzeniu po obniżeniu napięcia.
- **Opóźnienie w pomiarze FPS** - PC Latency (ze znaczników Reflex gry, gdy
  je ma) albo czas od klatki do ekranu, obok średnich FPS, 1% low, 0.1% low,
  płynności i prawdopodobnej przyczyny każdego zacięcia (limit mocy, dysk,
  DPC sterownika, inne programy).
- **Intel Power Plan, AMD Power Plan i strojenie procesora na czas gry** - plan
  zasilania dla gier dobrany do producenta procesora (Intel: EPP 0 i pełne
  taktowanie; AMD: EPP 0 z parkowaniem rdzeni zostawionym sterownikowi
  chipsetu) włączany tylko na czas gry, procesy gry na
  rdzeniach P, zdejmowanie trybu wydajności, podtrzymywany rdzeń przerwań
  karty, a na procesorach Intel 12.-14. generacji wyłączone na czas gry
  prefetchery L2 rdzeni E (zmierzone: 1% low +4 %, opóźnienie -11 %).
- **Kompilacja shaderów z plików gry** dla około 20 silników, **Fast Load**
  (gry w RAM), **naprawa** ustawień zostawionych przez programy do
  "optymalizacji" i **nakładka w grze**, która niczego do gry nie wstrzykuje.

## Programy, których już nie potrzebujesz

Przy Tune Center do codziennego grania te programy są zbędne:

| Program | Co go zastępuje w Tune Center |
|---|---|
| **CPU-Z** | zakładka CPU (model, zegary rdzeni, temperatury, napięcia) i wynik procesora w BENCH |
| **GPU-Z** | NVIDIA > Overclock > Informacje: czujniki na żywo z wykresami, stan Resizable BAR |
| **Cinebench** | BENCH: wynik jedno- i wielowątkowy z najwyższą temperaturą i mocą - do porównań przed/po na Twoim komputerze |
| **NVIDIA App** | ustawienia 3D, nadpisania i wersje DLSS, RTX HDR i Vibrance, Smooth Motion, nakładka, aktualizacje sterownika - zostaw ją tylko do nagrywania rozgrywki |
| **AMD Software / Ryzen Master** | zakładka RADEON (ustawienia 3D, FSR, FreeSync) i CPU (Curve Optimizer, Curve Shaper, limity PBO) |
| **Programy wentylatorów płyty głównej (Smart Fan i podobne)** | zakładka FAN: wentylatory płyty i karty, krzywe, profile przełączane przez grę |
| **Mierniki DPC (LatencyMon i podobne)** | TUNE > Stutter: czasy DPC i ISR każdego sterownika i rdzenie przerwań |
| **SCSKiller** | Shader compilation - jego czytniki silników są przetłumaczone do Tune Center (zob. Licencja) |
| **MSI Afterburner + RTSS, Intel XTU / ThrottleStop, FanControl, PresentMon, NVIDIA Profile Inspector, DLSS Swapper** | podkręcanie i krzywa V/F, nakładka, limity mocy i undervolt procesora, krzywe wentylatorów, pomiar FPS, ustawienia profili sterownika, podmiana bibliotek DLSS |

## O programach do "optymalizacji" i listach tweaków

Optymalizatory "jednym kliknięciem", skrypty "debloat" i listy wpisów do
rejestru kopiowane po internecie powtarzają w większości te same wartości,
rzadko zmierzone. Gdy przejrzeliśmy takie skrypty i zmierzyliśmy ich pomysły
na prawdziwym sprzęcie, wiele zmian nie dawało nic, część skryptów zapisywała
wartości błędnie (więc nigdy nie działały), a część szkodziła: wyłączała
Windows Defender, wyłączała odzyskiwanie karty po zawieszeniu (wtedy
zawieszenie karty zamraża cały komputer), kasowała pliki sterownika albo nie
pozwalała procesorowi nigdy odpocząć. Tune Center działa odwrotnie: każda
zmiana ma opis efektu i kosztu, oryginalna wartość trafia do kopii, każdy
zapis jest sprawdzany odczytem, wszystko cofa się jednym kliknięciem - a
każdą zmianę możesz **zmierzyć** na swoim komputerze, zanim ją zostawisz.
Strona TUNE > System naprawia też ustawienia zostawione przez takie programy.

## Wymagania

- Rust: https://rustup.rs (toolchain `stable-x86_64-pc-windows-msvc`,
  instalator poprosi o Visual Studio Build Tools)
- Sterownik PawnIO (https://pawnio.eu) - dostęp do procesora, pamięci i
  układu Super I/O płyty głównej (opcjonalny)
- Sterownik Nvidia, AMD Adrenalin albo Intel (dla zakładki karty graficznej)

## Budowanie i uruchamianie

W PowerShell, w katalogu projektu:

    .\build.ps1

Gotowy program trafia do `dist\` (`tunecenter.exe`, moduły PawnIO w
`modules\` i teksty licencji w `licenses\`). Uruchom `dist\tunecenter.exe`,
a nie plik z `target\release` - tam nie ma modułów. Pierwsze budowanie
instaluje narzędzie cargo-about, które zapisuje noty licencyjne bibliotek
Rust. Program działa bez uprawnień
administratora (karta graficzna, panel Nvidia, kompilacja shaderów, dyski);
administrator jest potrzebny do zakładki CPU, temperatury i mocy procesora,
wentylatorów płyty głównej, zmiany HAGS i autostartu - przycisk "Uruchom
jako administrator" w pasku stanu uruchamia program ponownie z pytaniem UAC.

Parametry:

- `--demo` - symulowana karta graficzna, nic nie trafia do sprzętu
  (dobre na pierwsze uruchomienie),
- `--minimized` - start zminimalizowany (używa go autostart).

## Instalator

1. Zainstaluj Inno Setup 6.3 lub nowszy: `winget install JRSoftware.InnoSetup`
2. Uruchom `.\build-installer.ps1`

Powstanie `installer-output\TuneCenter-Setup.exe`. Instalator:

- kopiuje program do `C:\Program Files\Tune Center` i tworzy skrót w menu Start,
- sprawdza, czy jest sterownik PawnIO; gdy go brak albo jest starszy niż
  2.2.0, proponuje go zainstalować lub zaktualizować przez `winget` (pole
  wyboru); .NET nie jest potrzebny,
- przy aktualizacji usuwa pliki dawnego procesu czujników (`sensor-bridge`),
- podaje wydawcę "Atimaniac" (Programy i funkcje, właściwości pliku),
- usuwa wpis "zawsze jako administrator" ze starszych wersji,
- przy odinstalowaniu usuwa zadanie autostartu i pliki ustawień.

Sterownika Nvidia instalator nie instaluje.

### Aktualizacja

Uruchomienie nowszego instalatora na komputerze, na którym Tune Center już
jest, działa jako aktualizacja:

- na starcie pojawia się pytanie z wersją zainstalowaną i nową,
- kreator pokazuje "Gotowy do aktualizacji" i przycisk "Aktualizuj",
- działający program (także schowany w zasobniku) jest zamykany,
- pliki są podmieniane w tym samym katalogu, a ustawienia, profile
  wentylatorów, profile GPU i autostart zostają.

Przy tej samej wersji instalator proponuje ponowną instalację (naprawę),
a przy starszej ostrzega przed zastąpieniem nowszej.

Przed zbudowaniem nowego instalatora trzeba podnieść numer wersji w dwóch
miejscach: `version` w `Cargo.toml` i `AppVersion` w `installer.iss`.

## Wersja przenośna (portable)

`.\build-portable.ps1` (uruchamiany też na końcu `build-installer.ps1`)
tworzy `portable-output\TuneCenter-Portable.zip` z folderem `TuneCenter\`:
zawartością `dist\` i plikiem `portable.txt`. Archiwum rozpakowuje się
w dowolnym miejscu (np. na pendrive) i uruchamia `tunecenter.exe`.

Plik `portable.txt` obok programu oznacza wersję przenośną. Wtedy:

- ustawienia i profile są jak zawsze zapisywane w folderze programu,
- benchmark Tune Mark jest pobierany do `TuneMark\` w folderze programu
  (a nie do `%LOCALAPPDATA%`),
- bez `default-language.txt` (pisze go tylko instalator) język programu
  wynika z języka Windows,
- przycisk UPDATE pobiera załącznik `*Portable.zip` wydania, rozpakowuje go
  (`tar.exe` z Windows), podmienia pliki w folderze programu (działający
  `tunecenter.exe` jest przemianowany na `.old` i usuwany przy następnym
  starcie), zostawia ustawienia i uruchamia program ponownie,
- sterownika PawnIO nic nie instaluje: `winget install namazso.PawnIO`.

Do każdego wydania trzeba dołączyć oba pliki: `TuneCenter-Setup.exe`
i `TuneCenter-Portable.zip`.

## Karta graficzna (NVIDIA > Overclock)

Podzakładka Overclock jest pierwsza w zakładce NVIDIA i działa także na
kartach AMD oraz wtedy, gdy pozostałe podzakładki (panel Nvidia) są
niedostępne.

- **Informacje**: czujniki karty jak w GPU-Z - wiersz z nazwą, wartością
  (bieżąca, najmniejsza, największa albo średnia) i wykresem z 2 minut na
  całą szerokość (najechanie kursorem pokazuje wartość i czas odczytu):
  zegary GPU, pamięci i wideo, temperatura pamięci, hotspot (na RTX 50
  przez PawnIO), zajęta pamięć, obciążenie GPU, silnika wideo i
  magistrali, enkoder, dekoder, napięcie. Przycisk "Ukryte" rozwija mniej
  istotne odczyty: PCIe TX/RX, obciążenie kontrolera pamięci, pobór mocy
  karty i układu GPU, % TDP, zajęta pamięć systemu. Nad wierszami: przyczyna
  ograniczenia zegarów, stan P, łącze PCIe, pamięć karty, TDP; poniżej aktywne
  offsety. Temperatura karty i procesora jest w SENSORS, wentylator w FAN.
  Źródła: NVML (oficjalne), NVAPI, Windows. Moc na złączu 16-pin i w slocie
  PCIe oraz ich napięcia nie są dostępne w publicznym API Nvidii.
- **Zegary**: offset rdzenia; zakres suwaka podaje sterownik.
- **Pamięć** (NVIDIA): suwak offsetu, blokada offsetu ("Przywróć fabryczne"
  zeruje wtedy krzywą i rdzeń, a pamięć zostawia) i szukanie najlepszego
  offsetu. Program sprawdza
  kolejne offsety (szybko: co 500 MHz do +2000, dalej co 250; dokładnie: dwa
  razy gęściej i po 60 s na krok), zawsze także ten ustawiony teraz. Przy każdym
  szuka błędów i mierzy przepustowość. Wykres i tabela pokazują każdy krok:
  zegar, przepustowość, zysk, błędy i ocenę (PASS, bez zysku, zwalnia, błędy,
  awaria). GDDR6X i GDDR7 przy za wysokim zegarze powtarzają transfery zamiast
  psuć dane, więc zalecany jest najniższy offset bez błędów z przepustowością w
  granicach 0,5 % najlepszej. Zalecenie można od razu ustawić, potwierdzić
  testem 5 min i zapisać w profilu. Po teście wraca offset sprzed niego;
  ostatni wynik zostaje w `gpu-mem-scan.json`. Jeśli test zawiesi komputer,
  po starcie program podaje offset, przy którym się urwał.
- **Krzywa V/F**:
  - przeciągnij punkt w pionie, aby zmienić zegar przy danym napięciu,
  - Shift + przeciąganie przesuwa całą krzywą,
  - "Wyrównaj w prawo" ustawia wszystkie punkty na prawo od zaznaczonego
    (wyższe napięcie) na jego częstotliwość (undervolting), a pięciu punktom
    tuż poniżej daje jego offset - bez tego łagodnego zejścia zegar pod limitem
    gwałtownie spada i karta może nie osiągać ustawionego zegara,
  - po "Wyrównaj w prawo" obok przycisków widać "Limit napięcia: X mV".
    Po każdym "Zastosuj" program odczytuje krzywą z karty i obniża punkty
    o wyższym napięciu, które sterownik zaokrąglił powyżej zaznaczonego -
    inaczej karta sięgałaby po ich napięcie. Ręczna zmiana pojedynczego
    punktu wyłącza to pilnowanie,
  - "Ten sam offset wszędzie" nadaje wszystkim punktom offset zaznaczonego,
  - szara linia to krzywa fabryczna, żółty krzyż to bieżący punkt pracy.
- **Szukanie undervoltu** (nad krzywą V/F, karty Nvidia): najniższe stabilne
  napięcie i najwyższy stabilny zegar przy nim. Test Tune Mark na
  ustawieniach fabrycznych wyznacza zegar celu (zegar pod obciążeniem,
  w krokach po 15 MHz jak w sterowniku - cel spoza siatki sterownik zaokrągla
  tak, że karta sięga po wyższe napięcie). Faza „napięcie”: krzywa płaska od
  coraz niższego napięcia (co 25 mV, do wyboru 12,5 i 50 mV) na tym samym
  zegarze, do pierwszej niestabilności, granicy sterownika (+1000 MHz na
  punkt) albo gdy napięcie pracy przestaje spadać. Faza „zegar”: przy
  najniższym stabilnym napięciu zegar w górę co 30 MHz do pierwszej
  niestabilności. Wynik: najwyższy stabilny zegar minus 30 MHz zapasu,
  potwierdzony dwoma przebiegami (nieudane potwierdzenie obniża zegar
  o 15 MHz). Niestabilność = awaria lub zawieszenie testu albo błąd
  sterownika w dzienniku Windows. Tabela pokazuje każdy krok: fazę, limit
  i cel, zmierzony zegar i napięcie, wynik, moc, wynik na wat i temperaturę,
  z oznaczeniem najlepszego wyniku na wat i najlepszego kompromisu. Po
  szukaniu karta wraca do ustawień sprzed niego; „Zastosuj wynik” albo
  „Zastosuj” przy wierszu ustawia krzywą, którą zapisuje się w profilu 1-5.
  Pamięć karty nie jest zmieniana. Stan jest zapisywany przed każdym krokiem
  (`gpu-undervolt.json`) - po zawieszeniu „Wznów” liczy ten krok jako
  niestabilny. Na RTX 5070 wynik to około −1–2 % wydajności przy −30 % mocy.
- Zmiany trafiają do karty dopiero po kliknięciu **Zastosuj**. Zapis jest
  od razu odblokowany - nie ma już osobnego pola potwierdzenia.
- **Profile 1-5**: kliknij "Zapisz" - numery od 1 do 5 zaczną pulsować -
  i wybierz numer, pod którym zapisać bieżące ustawienia. Kliknięcie numeru
  poza trybem zapisu wczytuje profil (do karty trafia po "Zastosuj").
  Puste sloty są wyszarzone. Plik: `gpu-profiles.json` obok programu;
  pojedynczy profil ze starszej wersji trafia do slotu 1.
  Profile GPU są osobne od profili wentylatorów.
- **Uruchamiaj profil z Windows**: program pamięta ostatnio zapisany lub
  wczytany profil (`gpu-settings.json`) i po zaznaczeniu tego pola stosuje
  go przy każdym swoim uruchomieniu. Żeby działo się to przy starcie
  systemu, trzeba też włączyć "Uruchamiaj z Windows" w zakładce OPTIONS.
  Zabezpieczenie: jeśli po automatycznym zastosowaniu profilu program nie
  przepracuje minuty (zawieszenie albo restart komputera), przy następnym
  starcie opcja wyłącza się sama i karta zostaje na ustawieniach
  fabrycznych. Zwykłe zamknięcie programu nie jest liczone jako zawieszenie.
- **Eksportuj / Importuj**: zapisuje bieżące ustawienia do wybranego pliku
  `.json` i wczytuje je z powrotem, np. po ponownej instalacji programu lub
  systemu. Import wstawia ustawienia do edycji: "Zastosuj" wysyła je do
  karty, a "Zapisz" i numer zachowuje je w programie. Plik pamięta
  producenta karty i nie wczyta się na karcie drugiego producenta.
- Gdy program nie znajdzie karty Nvidia ani AMD, podzakładka działa w trybie demo.

## Panel Nvidia (zakładka NVIDIA)

Podzakładki poza Overclock są zbudowane wyłącznie na oficjalnym, publicznym NVAPI SDK
(https://github.com/NVIDIA/nvapi, licencja MIT) - bez funkcji
nieudokumentowanych. Działa niezależnie od trybu `--demo`.

- **DLSS** - nadpisania DLSS jak w NVIDIA App, globalnie albo dla wybranej
  gry (ten sam wybór profilu co w "Ustawieniach 3D"): Super Resolution
  (nadpisanie, model/preset - także "Najnowszy", tryb od Ultra wydajności
  po DLAA, własna skala renderowania 33-100%), Ray Reconstruction (to samo),
  Frame Generation (nadpisanie, model, tryb - także dynamiczny, mnożnik
  generowanych klatek, docelowy FPS) oraz DLAA, "Wydajność = Ultra
  wydajność" i nadpisanie w grach ze Streamline. Na kartach RTX serii 20 i 30
  sekcja Frame Generation pokazuje uwagę, że sterownik wykonuje je dopiero
  od serii RTX 40. Wszystkie ustawienia są w
  publicznym `NvApiDriverSettings.h` (SDK R620); zapis z weryfikacją odczytem
  i kopią zapasową jak w "Ustawieniach 3D". Zmiany działają od następnego
  uruchomienia gry. Osobna sekcja **Smooth Motion**: generowanie klatek przez
  sterownik w grach bez DLSS Frame Generation (karty RTX 40 i 50) oraz
  dozwolone API (DirectX 12, DirectX 11, Vulkan). **Wskaźnik DLSS**:
  przełącznik napisu, który sterownik rysuje w grze (wersja DLSS, preset,
  rozdzielczość renderowania) - tak widać, czy nadpisania działają. Na dole
  strony tabela **wersji DLSS, FSR i XeSS w zainstalowanych grach** oraz
  **podmiana biblioteki** w wybranej grze na inną wersję: z innej gry na tym
  komputerze albo ze wskazanego pliku. Przyjmowany jest tylko plik o tej
  samej nazwie z ważnym podpisem NVIDIA, AMD lub Intel; oryginał zostaje obok
  jako kopia (`.tcbak`) i wraca przyciskiem "Przywróć oryginał". Przy grach z
  anti-cheatem podmiana wymaga osobnego potwierdzenia ryzyka. Program niczego
  nie pobiera z sieci.
- **Ustawienia 3D** - jak "Zarządzaj ustawieniami 3D": V-Sync (także
  adaptacyjna i szybka), maks. klatek przygotowanych, limit FPS, osobny limit
  FPS dla gry w tle (po Alt+Tab), **RTX HDR** (włączenie, jasność szczytowa,
  szarość środkowa) i **RTX Dynamic Vibrance** (włączenie, intensywność,
  nasycenie) globalnie albo dla wybranej gry,
  technologia monitora, preferowane odświeżanie, tryb zarządzania energią,
  filtrowanie tekstur i anizotropowe, antyaliasing, okluzja otoczenia i
  ustawienia VR.
  - "Ustawienia globalne" albo "Ustawienia programu": wybór z listy profili
    Nvidii (wyszukiwarka) lub "Dodaj program..." (plik .exe). Na górze listy
    są zainstalowane gry (Steam, Epic i pozostałe wykrywane sklepy) z
    dopasowanym profilem sterownika; gra bez profilu ma dopisek "(utwórz
    profil)" i kliknięcie tworzy własny profil dla jej pliku. W profilu
    programu ustawienie dziedziczone z globalnego ma dopisek "(globalne)",
    a przycisk "globalne" wraca do ustawienia globalnego.
  - Profile utworzone przez Ciebie (★) można usunąć; profile Nvidii tylko
    przywrócić do domyślnych.
  - "Zaawansowane" pokazuje surowe wartości wszystkich ustawień sterownika
    (ok. 130) z możliwością edycji wartości DWORD.
  - Zmiany są trwałe (jak w panelu Nvidia). Przed pierwszą zmianą w danym
    uruchomieniu programu powstaje kopia całej bazy ustawień w katalogu
    `nvidia-backup` obok programu; "Przywróć z kopii" wczytuje ją z powrotem.
    Każdy zapis jest sprawdzany ponownym odczytem.
- **Ekran** - rozdzielczość, częstotliwość odświeżania, obrót i skalowanie.
  Lista zawiera tryby przyjęte przez sterownik w teście bez zmiany obrazu,
  ograniczone do natywnej rozdzielczości i maksymalnego odświeżania z EDID
  monitora.
- **Kolor i HDR** - "Domyślne ustawienia koloru" albo ustawienia Nvidia:
  format (RGB / YCbCr444 / 422 / 420), głębia (6-12 bitów), zakres
  dynamiczny (pełny / ograniczony); niedostępne połączenia są wyszarzone.
  HDR10 włącz/wyłącz, gdy monitor go obsługuje.
- **G-SYNC** - tryb G-SYNC (pełny ekran / pełny ekran i okno), wskaźnik na
  ekranie, G-SYNC Compatible dla monitora i bieżący stan VRR.
- **OLED fix** - ukryta wartość sterownika `vrrFrameSplitBehavior` w kluczu
  karty (`HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-…}\000N`).
  0x80010055 = najniższy mnożnik klatek przy VRR (1× aż do 48 FPS zamiast
  podwajania np. 60 FPS → 120 Hz, które na OLED daje migotanie jasności);
  0x80000032 = zachowanie NVIDIA, ale rzadsze przełączanie. „Wyłącz” usuwa
  wpis. Działa po restarcie; program przywraca wpis po czystej instalacji
  sterownika. Wymaga administratora.
- **ReBAR** - Resizable BAR dla wybranej gry. Z ReBAR procesor zapisuje dane
  dla karty prosto do VRAM przez PCIe zamiast najpierw do RAM. Sterownik
  NVIDIA robi tak tylko w grach, którym ustawił to w profilu; strona pokazuje
  stan każdej zainstalowanej i zmierzonej gry (włączony przez NVIDIA,
  wyłączony celowo przez NVIDIA, stara droga przez RAM) i włącza go w profilu
  gry (ustawienie 0x000F00BA). „Cofnij” przywraca dokładnie poprzedni stan
  (usuwa profil, jeśli powstał dla tej zmiany). Przy grze pojawia się
  porównanie pomiarów FPS sprzed zmiany i po niej z oceną: lepiej, gorzej,
  bez wyraźnej różnicy. Działa od następnego uruchomienia gry.

Zmiany ekranu (tryb, kolor, HDR) działają najpierw na
próbę: przez 15 s można je zachować albo cofnąć, a bez odpowiedzi wracają
same - także przy oknie schowanym w zasobniku i przy zamknięciu programu.

Czego nie ma, bo publiczne NVAPI tego nie udostępnia: Digital Vibrance,
jasność/kontrast/gamma pulpitu, ustawienia wideo, konfiguracja PhysX, DSR
i tryb niskich opóźnień "Ultra" (dostępne jest "maks. klatek przygotowanych
= 1", czyli "Wł.").

### Shader compilation (w budowie)

Kompilacja shaderów gier z góry, do pamięci podręcznej sterownika, żeby gra
nie musiała tego robić w trakcie rozgrywki ("shader stutter"). Nvidia nie
udostępnia pobierania gotowych shaderów; Tune Center czyta je z plików gry.

- **Teraz**: wyszukiwanie zainstalowanych gier (Steam, Epic Games, GOG,
  Ubisoft Connect, EA app, Xbox), rozpoznanie silnika i jego wersji, API
  grafiki (z logu Unity / konfiguracji Dagora), anty-cheatu i plików
  shaderów; rozmiar pamięci podręcznej shaderów sterownika (oficjalne
  ustawienie DRS) i zajętość folderu `%LOCALAPPDATA%\NVIDIA\DXCache`.
- **Etap 2 (gotowy)**: Dagor Engine DirectX 12 - przycisk
  "Kompiluj shadery" w szczegółach gry kompiluje shadery obliczeniowe
  (compute) oraz potoki graficzne odtworzone z pamięci potoków gry
  (`cache\dx12.cache`, powstaje po pierwszej sesji w DX12): pary VS/PS,
  topologia, układ wejścia, formaty celów renderowania i stan (blending,
  głębia, rasteryzacja). Active Matter: 5525 potoków graficznych. Kompiluje sterownik Nvidii przez
  Direct3D 12, w procesie nazwanym tak jak gra (pamięć podręczna sterownika
  jest przypisana do nazwy pliku .exe), z gniazdem rozszerzeń shaderów
  ustawionym jak w grze (`NvAPI_D3D12_SetNvShaderExtnSlotSpace`). Gra musi
  być zamknięta. Pierwsza kompilacja Active Matter: ok. 5-7 min; kolejna,
  z pamięci podręcznej, ok. 20 s.
- **Etap 3 (gotowy)**: Unity DirectX 11 - Tune Center wyszukuje w plikach
  gry (luźne pliki i paczki `.bundle`) wszystkie shadery DirectX 11 ze
  wszystkimi wariantami, a sterownik Nvidii kompiluje je przez Direct3D 11
  w procesie nazwanym jak gra, partiami (każda na nowym urządzeniu, z
  czekaniem na zakończenie kompilacji w sterowniku). Pillars of Eternity:
  2640 shaderów; Last Epoch: ok. 196 tys. shaderów, ok. 17 min.
- **Stan i kolejka (gotowe)**: kolumna „Stan” (Skompilowano dd.mm /
  Nowy sterownik - skompiluj ponownie / Gra zaktualizowana / Nie
  kompilowano), szczegóły ostatniej kompilacji (sterownik, API, liczby,
  czas, rozmiar pamięci podręcznej gry), przycisk „Kompiluj wszystkie
  wymagające” (kolejka - gry po kolei, uruchomione gry są pomijane) i
  opcja kompilacji w tle po instalacji nowego sterownika NVIDIA (sterownik
  czyści swoją pamięć podręczną). Wyniki w `shader-state.json`.
- **Unreal Engine DirectX 11 (gotowy)**: gry z klasyczną paczką `.pak`
  (wersja 10-11) bez szyfrowania. Tune Center czyta archiwa shaderów SM5
  (`ShaderArchive-*-PCD3D_SM5.ushaderbytecode`) z paczki, rozpakowuje Oodle
  (crate `oozextract`, albo `oo2core_*.dll` z gry) i kompiluje DXBC przez
  Direct3D 11 pod nazwą `*-Shipping.exe` gry. API gry z `DefaultEngine.ini`
  w paczce. Palworld: 56 690 shaderów, 5 min, ponownie 25 s. Gry z
  szyfrowanymi paczkami (np. The Finals) są oznaczone jako nieobsługiwane
  (Tune Center nie łamie zabezpieczeń gier). Gry z kontenerami IoStore
  (`.utoc`/`.ucas`) - biblioteki shaderów SM5 z kontenerów.
- **Unreal Engine DirectX 12**: gdy gra ma pamięć potoków
  (`*.upipelinecache` w paczce albo w `Saved`), Tune Center odtwarza z niej
  potoki graficzne i obliczeniowe: shadery SM6 z archiwów gry, root signature
  budowana tak jak w silniku (zależnie od wersji UE 5.x odczytanej z .exe),
  formaty i stan potoku. Potoki z mesh shaderami są pomijane.
- **Dagor Engine DirectX 11**: wszystkie shadery ze zrzutu
  `compiledShaders\game.ps50.shdump.bin` (kontenery DXBC) tą samą drogą co
  Unity. Active Matter: 8632 shadery, ok. 90 s.
- **Source 2 DirectX 11** (np. Counter-Strike 2): shadery DirectX z plików
  `.vcs` w paczkach VPK (`shaders*_dir.vpk`), także z ramek zstd.
- **REDengine 3 DirectX 12** (Wiedźmin 3): shadery materiałów i silnika z
  pamięci shaderów gry (`content\content0\shaderdx12_0.cache` i
  `staticshaderDx12_0.cache`, kompresja zlib), potoki z technik gry, trzy
  root signature silnika (compute, z teselacją lub GS, pozostałe). Na
  kartach NVIDIA tworzony jest tylko potok, który wnosi nowy shader.
- **Czytniki silników** (z samych plików gry, bez kluczy i bez
  odszyfrowywania): RAGE gen9 (GTA V Enhanced, DX12 - biblioteki shaderów z
  archiwów `update\*.rpf` po sygnaturze), ForzaTech (Forza Horizon, DX12 -
  shadery w archiwach zip z wbudowaną root signature), Santa Monica (God of
  War Ragnarök, DX12 - programy z paczek `*.shaderpack` z root signature
  gry; God of War 2018, DX11), Northlight (Control, DX12 - rekordy potoków,
  dwie root signature silnika), Luminous Studio (Final Fantasy XV, DX11 -
  archiwa EARC), Frostbite (DX11 - bloki archiwów `cas_NN.cas`; bloki
  zaciemnione i ze słownikiem gry są pomijane), CRYENGINE (Hunt: Showdown,
  DX12 - root signature z układów zasobów gry), Snowdrop (Star Wars Outlaws,
  DX12), Nixxes (Ghost of Tsushima, Ratchet & Clank, DX12 - root signature
  znanej wersji gry), Stingray (Helldivers 2, DX11), Tank (Overwatch, DX11),
  Zouna (A Plague Tale: Requiem, DX12) i Dawn (Guardians of the Galaxy, DX12
  - potoki z plików potoków gry). Żadna z tych gier nie była sprawdzona na
  prawdziwych plikach - tylko testy na danych syntetycznych.
- **Unreal Engine DirectX 12 bez pamięci potoków**: potoki z map shaderów
  SM6 z bibliotek gry (shadery wierzchołków i pikseli łączone po
  semantykach), root signature budowane jak w silniku danej wersji (UE
  4.20-5.8). Palworld: 62 948 shaderów, 96 211 potoków (na NVIDIA 65 628).
- **Gry DirectX 12 dowolnego silnika**: kontenery DXIL/DXBC z wbudowaną
  root signature (część `RTS0`) wycinane z plików gry - pliki z „shader”,
  „pso” itp. w nazwie w całości, pozostałe najpierw próbkami. Shadery
  pikseli łączone z shaderami wierzchołków z tego samego pliku i z tą samą
  root signature po semantykach sygnatur; compute osobno. Shadery bez root
  signature (silnik buduje ją w trakcie gry) są pomijane.
- **Inne gry DirectX 11** (nierozpoznany silnik): próba - luźne pliki
  shaderów gry (`.cso`, `.fxo` itp.) przeszukiwane pod kątem kontenerów DXBC.
- **AMD i Intel**: sterowniki tych firm biorą pod uwagę także układ wejścia
  shadera wierzchołków, więc w DirectX 11 Tune Center tworzy go z sygnatury
  wejścia shadera (`ISGN`).
- **Raport** `tunecenter.exe --shader-report [fragment nazwy gry]` - tylko
  odczyt: zapisuje `tunecenter-shaders.txt` z tym, co program znajduje w
  plikach każdej gry (silnik, paczki, pamięci potoków, liczby shaderów).
- **"Wyczyść shadery"** (obok "Kompiluj shadery", z potwierdzeniem "Czy jesteś
  pewny, że chcesz wyczyścić?") usuwa skompilowane shadery gry z pamięci
  podręcznej sterownika Nvidia (`DXCache`) i Windows (`D3DSCache`, m.in.
  shadery DX12 skompilowane przez SCSKiller), dla DX11 i DX12. Nazwy plików w `DXCache`
  zawierają skrót nazwy .exe, którego algorytmu Nvidia nie publikuje, więc
  program ustala je pomiarem: kopia programu nazwana jak gra tworzy
  urządzenia D3D11 i D3D12, a pliki, które sterownik wtedy otworzył (i
  kolejne numery tego samego skrótu), należą do gry. Gra musi być zamknięta.
  Foldery `D3DSCache` (bazy SQLite, osobna dla każdej ścieżki .exe) są
  rozpoznawane po zapisanej w nich ścieżce programu - usuwane są wszystkie
  z nazwą exe gry: sama gra, kopie robocze SCSKiller i kompilacje Tune Center.
- **Wybór API (AUTO / DX11 / DX12)** w szczegółach gry. AUTO wybiera API, którego
  używa gra (konfiguracja gry albo jej log); DX11 i DX12 wymuszają dane API,
  o ile gra ma do niego shadery - pamięć podręczna sterownika jest osobna dla
  każdego API, więc kompilacja dla innego API niż gra pokazuje ostrzeżenie.
  Unity w DX12 jest niedostępne (potoki powstają dopiero w trakcie gry).
- Gry są tylko czytane: Tune Center niczego w nich nie zmienia, nie
  uruchamia ich i nie dodaje do nich plików (bezpieczne także przy
  anty-cheacie). Unity w DirectX 12 buduje potoki dopiero w trakcie gry,
  więc tego z samych plików zrobić się nie da.
- Auto Shader Compilation z NVIDIA App nie jest obsługiwane - wymaga
  niepublicznych funkcji NVAPI.

## Procesor

Program rozpoznaje producenta procesora i pokazuje tylko jego opcje: na
Ryzenie nie ma ustawień Intela i odwrotnie. Ustawienia trafiają do procesora
przez sterownik PawnIO i jego oficjalne moduły (pobierane przez `build.ps1`
do `dist\modules\`; przy nowszym wydaniu PawnIO.Modules moduły są pobierane
ponownie). Pola ustawień są od razu wypełnione wartościami odczytanymi z
procesora i można je zmieniać bez dodatkowego odblokowania.

**Zabezpieczenia.** Program nigdy nie zapisze więcej niż: Intel PL1 i PL2
300 W, PL4 500 W (PL4 "wyłączony", czyli bez limitu, też nie jest
zapisywany), mnożnik turbo 62x; AMD PPT 400 W, TDC i EDC 300 A. Dotyczy to
strony CPU, profili i stosowania ustawień przy starcie. Gdy BIOS ustawił
więcej (np. 4095 W albo "Motherboard limits"), pola pokazują najwyższą
dozwoloną wartość, a ostrzeżenie mówi, że zastosowanie obniży limit.

### Monitor (jak w Intel XTU)

Na górze zakładki CPU (procesory Intel) są odczyty co sekundę - te same, które
pokazuje Intel XTU. XTU czyta je własnym sterownikiem (`iocbios2.sys`, lista
czujników w `IntelOverclockingSDK`), z rejestrów MSR opisanych w Intel SDM;
Tune Center czyta te same rejestry przez moduł PawnIO `IntelMSR.bin`:

| Odczyt | Rejestr |
| --- | --- |
| Temperatura pakietu, TjMax | 0x1B1, 0x1A2 |
| Temperatura każdego rdzenia | 0x19C (na danym rdzeniu) |
| Moc pakietu / rdzeni / grafiki | liczniki energii RAPL 0x611 / 0x639 / 0x641, jednostki 0x606 |
| Napięcie rdzenia (VID) | 0x198 |
| Zegar każdego rdzenia, maks. P i E | APERF/MPERF (0xE8/0xE7), zegar bazowy 0xCE |
| Zegar cache (ring) | 0x621 |
| Aktywne ograniczenia (temperatura, PL1, PL2, prąd/EDP, VR...) | 0x64F |

Wymaga administratora i PawnIO.

### AMD Ryzen

Obsługiwane procesory do komputerów stacjonarnych:

| Procesor | Curve Optimizer | Curve Shaper | Limity PBO |
| --- | --- | --- | --- |
| Ryzen 3000 (Zen 2) | nie (procesor go nie ma) | nie | tak, niesprawdzone na sprzęcie |
| Ryzen 5000 (Zen 3) | tak, -30..+30 | nie | tak |
| Ryzen 7000 (Zen 4) | tak, -50..+30 | nie | tak |
| Ryzen 9000 (Zen 5) | tak, -50..+30 | tak, -50..+30 | tak |

- **Curve Optimizer**: kafelek dla każdego rdzenia z bieżącą wartością
  i polem nowej. "Wpisz do wszystkich" wypełnia pola jedną wartością; do
  procesora trafiają dopiero po "Zastosuj Curve Optimizer". Przed zapisem
  program sprawdza, czy odczyt marginesu działa, a po zapisie porównuje
  odczyt z zadaną wartością.
- **Stosuj przy starcie z Windows** (obok "Zastosuj Curve Optimizer"):
  zapamiętuje bieżący Curve Optimizer (`cpu-amd.json`) i stosuje go przy
  każdym uruchomieniu programu - przy starcie Windows razem z
  "Uruchamiaj z Windows" w OPTIONS. Jeśli komputer zawiesi się albo
  zrestartuje w ciągu minuty po takim zastosowaniu, opcja wyłącza się sama.
- **Ryzen 5000**: zapis marginesu idzie przez skrzynkę MP1 (polecenie 0x35),
  a odczyt kontrolny przez RSMU (0x7C). Jeśli odczyt nie działa na danym
  procesorze, program niczego nie zapisuje.
- **Curve Shaper** (Ryzen 9000): 15 marginesów - 5 zakresów częstotliwości
  x 3 zakresy temperatury. Dodaje się do Curve Optimizera. Wysyłane są tylko
  zmienione zakresy, a po każdym zapisie program porównuje odczyt całej
  tabeli z zadanymi wartościami. Gdy BIOS nie udostępnia odczytu, program
  niczego nie zapisuje. Nie jest stosowany przy starcie.
- **Limit temperatury (Tctl)**: 50-95 °C (Ryzen 5000: do 90 °C, Ryzen 7000
  X3D: do 89 °C). Odczyt na Ryzenach 7000 i 9000 ma znak zapytania do
  pierwszego potwierdzonego zapisu.
- **Limity PBO**: PPT (W), TDC (A), EDC (A) i skalar PBO (1x-10x), każdy
  wysyłany osobnym przyciskiem. Kolumna "Obecnie" pokazuje wartości
  z tabeli procesora (tabela PM), a pola startują od nich.
- **Potwierdzanie limitów**: układ tabeli PM zależy od jej wersji.
  Potwierdzone układy to 0x380804, 0x380805 i 0x380904 (Ryzen 5000),
  0x540004 (Ryzen 7000) oraz 0x620105 i 0x620205 (Ryzen 9000). Dla innych wersji wartość ma znak zapytania,
  dopóki nie ustawisz danego limitu: po zapisie program szuka zadanej
  wartości w tabeli i, jeśli leży w innym polu niż zakładane, poprawia
  odczyt. Gdy tabela nie pokazuje zadanej wartości, program mówi to wprost
  (płyta mogła ograniczyć limit).
- Mapa rdzeni pochodzi z procesora (w modelach 12-rdzeniowych numer rdzenia
  w systemie nie odpowiada wprost miejscu w układzie). Jeśli nie zgadza się
  z liczbą rdzeni widzianą przez system, Curve Optimizer jest wyłączany.
- Ustawienia działają do restartu lub uśpienia komputera. Zamknij Ryzen
  Master na czas zmian.
- Logika ma testy na symulowanym procesorze (24 testy). Na prawdziwym
  Ryzenie kod nie był uruchamiany.

### Intel

Co można zmieniać:

- **Limity mocy**: Turbo Boost Power Max (PL1), Turbo Boost Short Power Max
  (PL2), Turbo Boost Power Time Window i limit mocy szczytowej (PL4).
- **Offset napięcia** osobno dla rdzeni P, rdzeni E i cache (Ring),
  w zakresie -250..+50 mV.
- **Core IccMax** - limit prądu rdzeni (procesory 12., 13. i 14. generacji).
- **Mnożniki turbo** (jak "Active Core Ratio" / "Per-Core Tuning" w XTU):
  limit mnożnika rdzeni P (rejestr 0x1AD) i rdzeni E (0x650) dla każdej z
  8 grup aktywnych rdzeni. Zakres 8-80, przy większej liczbie aktywnych
  rdzeni mnożnik nie może być wyższy; grupy nieużywane (0) zostają bez zmian.
  Wymaga modułu IntelMSR.bin z PawnIO.Modules 0.2.12 lub nowszego oraz
  odblokowanego procesora (K) - zablokowany nie przyjmie zmian, a program
  przywróci poprzednie wartości.

Jak to działa:

- Pola są wypełnione wartościami odczytanymi z procesora; każda sekcja ma
  własny przycisk "Zastosuj".
- Przy każdym zapisie program odczytuje bieżącą wartość, podmienia tylko
  zmieniane pole, zapisuje i odczytuje ponownie. Jeśli procesor nie przyjął
  wartości, pojawia się błąd z tym, co zadano i co odczytano.
- Ustawienia działają do restartu komputera. Program nie zapisuje ich na
  stałe w procesorze - po zawieszeniu wystarczy restart.
- **Profile**: bieżące wartości z pól "Nowa wartość" (limity mocy, offsety
  napięcia, Core IccMax, mnożniki turbo) można zapisać jako nazwany profil
  (`cpu-intel.json`), a potem go zastosować, wczytać do pól, zmienić mu
  nazwę albo usunąć. "Zastosuj profil" zapisuje do procesora tylko sekcje,
  które się różnią. Profil zapisany na innym procesorze nie jest stosowany.
- **Przy starcie Windows stosuj**: wybrany profil jest stosowany przy każdym
  uruchomieniu programu - przy starcie Windows razem z "Uruchamiaj
  z Windows" w OPTIONS (zadanie Harmonogramu z najwyższymi uprawnieniami).
  Jeśli komputer zawiesi się albo zrestartuje w ciągu minuty po takim
  zastosowaniu, stosowanie przy starcie wyłącza się samo.
- Zamknij Intel XTU i ThrottleStop; korzystają z tych samych rejestrów.

Czego nie ma i dlaczego:

- **Mnożnik przypisany do konkretnego rdzenia** (np. "rdzeń 3 = 55x" w
  XTU) - polecenia XTU dla pojedynczego rdzenia nie są publicznie opisane;
  Tune Center ustawia mnożniki według liczby aktywnych rdzeni (jak wyżej).
- **Voltage Override** (stałe napięcie) i tryb napięcia - tylko odczyt.
- Profile i automatyczne stosowanie ustawień procesora.

Uwagi:

- Jeśli BIOS ma włączoną blokadę (Overclocking Lock, Undervolt Protection,
  blokada limitów mocy), procesor odrzuci zapis i program pokaże błąd.
- Na części płyt obowiązuje dodatkowy limit mocy po stronie płyty; wtedy
  działa niższy z dwóch i podniesienie PL1/PL2 w programie nic nie zmieni.
- Układ poleceń dla napięcia i IccMax pochodzi z projektu PowerMonkey
  (Alder Lake). Raptor Lake korzysta z tej samej platformy, ale nie był
  osobno potwierdzony.
- Logika zapisu ma testy na symulowanym procesorze (16 testów). Na
  prawdziwym procesorze kod nie był uruchamiany.

### Karty AMD Radeon

- Obsługiwany jest interfejs Overdrive 8, czyli seria RX 5000 i nowsze.
  Starsze karty pokazują tylko odczyty w "Informacje".
- **Zegary**: zamiast offsetów ustawia się bezwzględną wartość maksymalnego
  zegara rdzenia i pamięci (tak działa sterownik AMD).
- **Krzywa V/F** jest niedostępna (wyszarzona).
- W zakładce **Wentylatory** dla wentylatorów karty AMD niedostępny jest
  tryb "Krzywa"; zostają "Auto" i "Ręcznie".
- Profil GPU zapisany dla karty jednego producenta nie wczyta się na karcie
  drugiego (offsety i wartości bezwzględne nie są zamienne).
- Zamknij AMD Software: Adrenalin na czas strojenia - może nadpisywać
  ustawienia.

## Wentylatory

- **Auto (BIOS)** - wentylatorem steruje płyta główna (domyślnie).
- **Ręcznie** - stałe wysterowanie suwakiem.
- **Krzywa** - wysterowanie zależne od wybranego czujnika temperatury
  (domyślnie procesor); punkty krzywej przeciąga się myszą.

### Chłodzenie na USB

- **Huby Lian Li UNI FAN** (SL, AL, SL Infinity, SL V2, AL V2; USB
  0CF2:A100-A106): cztery grupy wentylatorów pojawiają się obok złączy płyty.
  Tryb Auto oznacza tu, że grupą steruje złącze wentylatora płyty głównej
  (sygnał PWM), do którego podłączony jest hub. Grupa, której nie ustawiono
  ręcznie ani krzywą, nie dostaje żadnego polecenia; grupa ustawiona wraca
  pod sterowanie płyty po wybraniu Auto, przy zamknięciu programu i po
  awarii. Program L-Connect może nadpisywać te ustawienia - najlepiej, żeby
  nie działał jednocześnie.
- **ASUS ROG Ryujin II / III** (chłodzenie wodne na USB): temperatura cieczy
  w czujnikach (także jako źródło krzywej), obroty pompy w jednej linijce
  nad kartami wentylatorów i wentylator bloku jako zwykła karta - tryb ręczny
  albo krzywa. Pompy program nie rusza: przy zmianie wentylatora odsyła
  urządzeniu jej źródło sterowania i wysterowanie dokładnie takie, jakie
  odczytał, a gdy odczytu nie da się potwierdzić, niczego nie ustawia. Tryb
  Auto przywraca wentylatorowi bloku wysterowanie sprzed pierwszej zmiany
  (także przy zamknięciu programu i po awarii).

**Profile:** zmiany zapisują się na bieżąco w aktywnym profilu. Aby utworzyć
kolejny (np. "Cichy", "Gry"), wpisz nazwę i kliknij "Zapisz jako nowy" -
powstanie kopia bieżących ustawień. Wszystko jest przechowywane
w `tunecenter-config.json` obok programu.

**Uruchamiaj z Windows** (pole w zakładce OPTIONS): tworzy zadanie `TuneCenter` w Harmonogramie zadań
Windows (przy logowaniu, z najwyższymi uprawnieniami, bez pytania UAC).
Program startuje wtedy zminimalizowany i od razu stosuje aktywny profil
wentylatorów. Po przeniesieniu programu do innego katalogu odznacz
i zaznacz pole ponownie.

### Profile gier

Karta „Profile gier” pokazuje gry wykryte w Steam, Epic, GOG, Ubisoft, EA
i Xbox; gry spoza launcherów dodaje się przyciskiem „Dodaj grę (.exe)”.
Każdej grze można przypisać profil wentylatorów („globalny” = bez zmiany).
Program co 2 s sprawdza uruchomione procesy (gra rozpoznawana po folderze
albo po wskazanym pliku .exe) i przełącza wentylatory na profil gry, a po
jej zamknięciu wraca do **profilu globalnego**. Przy kilku grach naraz
wygrywa ostatnio uruchomiona. Po starcie programu obowiązuje profil
globalny; „Edytowany profil” służy do zmiany ustawień dowolnego profilu.

### Puste złącza

Złącza płyty głównej, które pokazują 0 obr./min albo nie mają odczytu, są
ukryte, o ile działają w trybie Auto. Wentylatory karty graficznej są widoczne
zawsze (często stoją przy niskiej temperaturze). Ukryte złącza pokazuje
pole "Pokaż złącza bez wentylatora".

## Czujniki

Zakładka SENSORS pokazuje tylko najważniejsze temperatury: po jednym głównym
czujniku dla procesora, karty graficznej, płyty głównej, dysków i pamięci RAM
(jeśli sprzęt je udostępnia). Kafelki dzielą między siebie całe okno, więc
wszystkie są widoczne bez przewijania; liczba kolumn i wielkość cyfr zależą od
rozmiaru okna. Każdy kafelek ma plakietkę stanu (NORMALNA poniżej 65 °C,
WYSOKA od 65 °C, GORĄCO od 80 °C), zmianę z ostatnich 5 s, minimum i maksimum
oraz wykres z ostatnich 120 s (odczyt co sekundę, także gdy okno jest
schowane). Obroty wentylatorów są w zakładce FAN. Gdy układu czujników płyty
nie da się odczytać (np. Nuvoton NCT6683D z firmware producenta płyty),
temperatura płyty pochodzi ze stref termicznych ACPI Windows - tylko z takich,
których wartość się zmienia, a nie ze stałych wartości wpisanych przez BIOS.

## Power

- Osobny kafelek dla procesora i dla każdej karty graficznej: aktualny
  pobór mocy (W), średnia i maksimum z sesji oraz zużyta energia (Wh).
- **Razem**: suma poboru mocy, jej średnia i maksimum, łączna energia,
  czas sesji i przycisk "Wyzeruj licznik". Maksimum sumy to największa
  chwilowa suma, a nie suma osobnych maksimów.
- Każdy kafelek (procesor, karta, Razem) ma wykres z ostatnich 120 s, zmianę
  z ostatnich 5 s i plakietkę obciążenia: NISKI poniżej 35%, ŚREDNI do 80%,
  WYSOKI od 80% limitu mocy (procesor: PL2 Intel lub PPT AMD, karta: domyślny
  limit sterownika).
- Pasek sesji: czas, zużyta energia, koszt (cena za kWh i waluta w OPTIONS,
  domyślnie 0,90 zł; 0 ukrywa koszt) i "Wyzeruj licznik".
- Licznik działa od uruchomienia programu, także przy zminimalizowanym
  oknie. Przerwy dłuższe niż 5 s (uśpienie komputera) nie są doliczane.
- Razem to pobór samego procesora i karty graficznej według ich własnych
  czujników, a nie całego komputera; płyta, dyski, wentylatory i straty
  zasilacza nie są wliczone.
- **Cały komputer**: rozładowująca się bateria laptopa dostaje osobny
  kafelek z poborem całego komputera, za kafelkiem Razem i poza jego sumą.
  Dysków, chipsetu i urządzeń USB nie da się zmierzyć osobno - nie podają
  poboru mocy.
- Moc procesora wymaga uprawnień administratora i sterownika PawnIO.

## RGB - oświetlenie

Wszystkie obsługiwane podświetlenia w jednej zakładce (od 0.28.0; wcześniej
RAM i Skydimo były w OPTIONS - ustawienia przechodzą same). Dla każdego
urządzenia: **Bez zmian** (program nie dotyka podświetlenia albo oddaje
sterowanie urządzeniu), **Kolor** (jeden kolor z jasnością 0-100 % i
efektem) albo **Wyłączone**. Efekty wykonuje samo urządzenie, a lista
pokazuje tylko te, które ono ma: stały kolor, oddychanie, miganie, cykl
kolorów, tęcza (fala); do tego szybkość (wolno / średnio / szybko). Przy cyklu
kolorów i tęczy urządzenie używa własnych kolorów. Skydimo i karty NVIDIA -
tylko stały kolor. "To samo ustawienie na wszystkich urządzeniach" ustawia jeden
kolor wszędzie. "Szukaj urządzeń ponownie" po podłączeniu nowego sprzętu.

Program niczego nie zapisuje w pamięci urządzeń: po wyłączeniu zasilania
wracają do swoich efektów, a Tune Center ustawia kolor ponownie przy każdym
starcie (także z autostartem Windows). Wykrywanie to same odczyty; pierwszy
zapis następuje dopiero po wyborze trybu. Aplikacje producentów (G HUB,
Armoury Crate, iCUE, MSI Center, RGB Fusion, SkyDimo) i OpenRGB mogą
nadpisywać ustawienia - najlepiej, żeby nie działały jednocześnie.

| Urządzenia | Jak | Sprawdzone |
|---|---|---|
| Pamięć RAM z kontrolerem ENE (np. G.Skill Trident Z RGB) | SMBus przez moduł PawnIO `SmbusI801.bin` (Intel) albo `SmbusPIIX4.bin` (AMD); wymaga administratora | tak ("DIMM_LED-0103", Intel; magistrala AMD sprawdzona z pamięcią Corsair) |
| Pamięć RAM Corsair (Vengeance RGB PRO, Dominator Platinum RGB, DDR4) | SMBus jak wyżej, kontroler Corsair 0x58-0x5F | tak (Vengeance RGB PRO, płyta AMD B450) |
| Taśmy Skydimo (USB CH340 1A86:7523) | port szeregowy, protokół Adalight, kolor powtarzany co sekundę | tak (SK0127) |
| Logitech G - klawiatury, myszy, odbiorniki LIGHTSPEED | HID++ 2.0, funkcje 0x8071 / 0x8070 wykrywane w urządzeniu | tak (G915 TKL na kablu) |
| Karty NVIDIA ze strefami oświetlenia w sterowniku (np. Founders Edition) | publiczne NVAPI `ClientIllumZones*` | odczyt (MSI RTX 5070 nie ma stref) |
| ASUS Aura (płyty główne i kontrolery ARGB na USB) | raporty HID 0xEC | nie |
| Gigabyte RGB Fusion 2 (USB, ITE 8297/5702/5711) | raporty "feature" 0xCC | nie |
| Corsair Lighting Node Core / Pro, Commander Pro, LS100 | raporty HID, tryb stałego koloru | nie |
| MSI Mystic Light (płyty główne MSI) | raport "feature" 0x52 - odczyt, zmiana stref, zapis | nie |
| ASRock Polychrome (płyty główne ASRock, USB 26CE:01A2) | raporty HID: odczyt stref, ustawienie trybu i koloru każdej strefy; ustawienia sprzed zmiany wracają przy oddaniu sterowania | nie |
| Hub Lian Li UNI FAN AL V2 (USB 0CF2:A104) | raporty "feature" 0xE0: kolory i efekt obu pierścieni czterech grup | nie |

- RAM: kontroler jest rozpoznawany wyłącznie odczytem (podpis w rejestrach
  0xA0-0xAF); zapis idzie tylko pod adresy 0x70-0x77, nigdy do pamięci SPD
  modułów (0x50-0x57). Adresy nie są przemapowywane - po włączeniu komputera
  wszystkie moduły odpowiadają razem pod 0x77. Kolor i tryb są sprawdzane
  odczytem. Efekt sprzed pierwszej zmiany jest zapamiętany i wraca po
  wybraniu "Bez zmian".
- Skydimo: aplikacja SkyDimo musi być zamknięta (zajmuje port). "Bez zmian"
  gasi taśmę i zwalnia port.
- Logitech, karta NVIDIA i MSI Mystic Light przywracają poprzedni efekt od
  razu po wybraniu "Bez zmian"; ASUS, Gigabyte i Corsair - po wyłączeniu
  zasilania.
- Karty graficzne partnerów
  (MSI, ASUS, Gigabyte…) z własnym układem podświetlenia na magistrali I²C
  karty nie są obsługiwane - zapis w złe miejsce tej magistrali mógłby
  uszkodzić kartę.

## TUNE - Auto Tune (przegląd systemu)

Pierwsza strona zakładki TUNE. Po otwarciu program sam przegląda komputer i
zbiera w jednej liście wszystko, co warto zmienić:

- **pozycje strony System** w stanie innym niż zalecany: Windows, plan i
  ustawienia zasilania, karta sieciowa, karta NVIDIA, tryb MSI przerwań,
- **ustawienia zmienione przez programy do "optymalizacji"** (jak w sekcji
  naprawy na stronie System) - do przywrócenia domyślnych,
- **HAGS** - zalecany tylko na kartach RTX 40 i 50, bo bez niego nie działa
  generowanie klatek DLSS.

Każda pozycja ma **efekt** (co da, z typowymi wartościami z dokumentacji i
testów) i **koszt** (co się traci, czy potrzebny jest restart). Zmiany
sprawdzone (udokumentowane przez Microsoft albo producentów) i naprawy są
zaznaczone od razu; zmiany zależne od sprzętu ("Do sprawdzenia") - nie.
"Zastosuj zaznaczone" zapisuje je z kopią oryginalnych wartości, a "Cofnij
zmiany Auto Tune" przywraca stan sprzed nich (naprawy przywracają domyślne
Windows, więc nie są cofane). Lista "Już ustawione" pokazuje, co jest w
porządku.

**Cofnięte zmiany**: aktualizacja Windows albo sterownika potrafi po cichu
przywrócić wartości domyślne. Gdy od ostatniego sprawdzenia zmienił się Windows
albo sterownik karty graficznej lub sieciowej, program minutę po starcie
sprawdza, czy zmiany Auto Tune są nadal na miejscu (wymaga administratora).
Jeśli nie, pokazuje to na pasku stanu, a na tej stronie wymienia cofnięte
pozycje z przyciskami "Zastosuj ponownie" i "Zostaw, jak jest". Sam niczego nie
zmienia.

Poniżej strona pokazuje programy w tle znane z powodowania zacięć, które
działają teraz (RGB, monitorowanie, nagrywanie, launchery, WebView2 - tylko
informacja, nic nie jest zamykane), i wnioski z ostatnich pomiarów FPS
(najczęstsza przyczyna zacięć, obraz przez kompozycję pulpitu, nakładki,
obce biblioteki bez podpisu).

**Różnica przed i po**: program zapamiętuje, kiedy zastosowano zmiany
(`auto_tune` w `tunecenter-config.json`). Gdy jest pomiar gry na stronie FPS
sprzed zmian i pomiar tej samej gry po nich, strona pokazuje tabelę: średni
FPS, 1% low, 0,1% low, płynność, zacięcia na minutę, udział klatek
wyświetlanych bezpośrednio i opóźnienie (gdy oba pomiary mają tę samą miarę:
PC Latency, klatka → ekran albo Present → ekran), ze zmianą w procentach
(zielony = lepiej). To faktyczna różnica na tym komputerze, a nie obietnica.

## TUNE - Test ustawień (Tune Mark)

Sprawdza, czy ustawienie ze strony System naprawdę coś zmienia na tym
komputerze. Dla każdego wybranego ustawienia, po przebiegu rozgrzewkowym, test
Tune Mark biegnie 6 razy w parach ABBA: bez zmiany, ze zmianą | ze zmianą, bez
zmiany | bez zmiany, ze zmianą (kolejność usuwa wpływ nagrzewania). Wynik to
różnica średnich z przebiegów z 95-procentowym przedziałem ufności (bootstrap
po parach); gdy przedział obejmuje zero, program pisze „brak dowiedzionego
efektu”, a zmniejszy od progu - „poniżej progu”. Obok średniej porównuje 95.
percentyl czasu klatki. Gdy
zalecana wartość jest już ustawiona, test sprawdza powrót do oryginału. Po
każdym przebiegu ze zmianą i po teście ustawienie wraca do stanu sprzed
testu. Testowane są tylko ustawienia działające bez restartu (bez sieci,
myszy, podświetlenia i szybkiego uruchamiania).

W tle każdego przebiegu:

- klatki i opóźnienie przez ETW (jak na stronie FPS),
- **reakcja systemu**: wątek o wysokim priorytecie budzony co 1 ms przez
  zegar wysokiej rozdzielczości - spóźnienie obudzenia (średnio, 99.
  percentyl). Zależy od timera, stanów uśpienia procesora, parkowania rdzeni
  i priorytetów, czyli tego samego, co opóźnia obsługę myszy,
- najdłuższe DPC/ISR sterowników (sesja jądra) i moc karty,
- opcjonalnie **obciążenie w tle**: wątki po 3 ms pracy i 3 ms przerwy na
  czwartej części procesorów logicznych (udają przeglądarkę i komunikator).

Tune Mark mierzy kartę graficzną: rdzenie P spowolnione do 3,8 GHz nie zmieniły
jego wyniku, więc test nie pokazuje zmian szybkości procesora.

Zmiana jest **wyraźna**, gdy przekracza próg (wynik i FPS 2 %, 1% low 3 %,
płynność i opóźnienie 5 %, reakcja systemu 10 %, DPC 15 %) i rozrzut między
przebiegami tego samego wariantu. Ocena: lepiej, gorzej, mieszane albo bez
wyraźnej różnicy. Wyniki zapisuje `setting-tests.json`. Jedno ustawienie to
ok. 5-6 minut. Globalny limit FPS sterownika NVIDIA (Max Frame Rate) jest na
czas testu zdejmowany i potem przywracany, także po przerwaniu - chyba że
testowany jest właśnie ten limit.

### Test NVIDIA Reflex

Na karcie NVIDIA z Tune Mark 1.2 lub nowszym lista testu ma pozycję „NVIDIA Reflex w Tune Mark (wyłączony wobec włączonego)”. Benchmark biegnie na zmianę z Reflex wyłączonym i włączonym; w obu wariantach wysyła znaczniki opóźnienia, więc porównywany jest czas od początku klatki do obrazu na ekranie. To ustawienie samego testu; w systemie nic się nie zmienia. Zmierzone na RTX 5070 w 2560×1440: opóźnienie 79,1 → 34,7 ms (−56%), wahania czasu klatki −55%, średni FPS −6%.

## TUNE - System (opóźnienia i DPC)

Ustawienia Windows, które wpływają na opóźnienie wejścia i czasy DPC. Każda
pozycja ma przełącznik pokazujący stan odczytany z systemu: ON (zielony) -
ustawiona wartość zalecana, OFF (czerwony) - wartość Windows, "n/d" - nie
dotyczy tego komputera. Kliknięcie przełącza; gałka przesuwa się dopiero po
zapisie i odczycie. Nad listą licznik włączonych pozycji. Przed pierwszą zmianą pozycji
oryginalna wartość trafia do `tune-backup.json` obok programu, a każdy zapis
jest sprawdzany odczytem. "Przywróć ustawienia Windows" cofa wszystko.
Oznaczenie RESTART: zmiana działa po ponownym uruchomieniu komputera.

Sprawdzone (Microsoft, producenci sprzętu):
- Memory Integrity i Virtual Machine Platform wyłączone (Microsoft: kilka %
  w grach; mniej ochrony jądra, bez WSL i maszyn wirtualnych).
- Karta sieciowa: Interrupt Moderation i Energy Efficient Ethernet wyłączone
  (karta restartuje się na kilka sekund).
- Karta sieciowa: oszczędzanie energii wyłączone - te ustawienia, które karta
  ma (Green Ethernet, Gigabit Lite, Advanced EEE, Power Saving Mode, Auto
  Disable Gigabit, Ultra Low Power Mode, Selective Suspend, wyłączanie karty
  przez Windows).
- Plan zasilania: USB Selective Suspend i PCI Express Link State Power
  Management wyłączone; plan Ultimate Performance (nie dla Ryzen X3D).
- Optymalizacje dla gier w oknie (Windows 11, gry DirectX 10 i 11 w oknie i bez
  ramki: mniejsze opóźnienie, VRR).
- Przyspieszanie wskaźnika myszy wyłączone (ruch liniowy, działa od razu).
- SysMain (Superfetch / Prefetch) wyłączony - tylko bez dysków HDD.
- Procesor: parkowanie rdzeni P i E wyłączone (bez wybudzania rdzeni przy
  nagłym obciążeniu; brakujący zakres ustawienia w rejestrze jest uzupełniany).
- NVIDIA (profil globalny): V-Sync włączona i limit klatek nieco poniżej
  odświeżania (dla G-SYNC), Low Latency Mode On.
- Telemetria NVIDIA wyłączona - jeden przełącznik: blokada wtyczek `_NvGSTPlugin`, `_NvTopps` i
  `_DisplayDriverRAS`, poziom logów usług NVIDIA 0 (rejestr, `arguments.txt`,
  pliki .conf, .json i .nvi) i adres serwera telemetrii w plikach NVIDIA App
  zamieniony na 0.0.0.0. Nie usuwa plików i nie zmienia plików .inf. Usługi
  NVIDIA uruchamiają się ponownie. Bez wpływu na FPS; Automatyczne podkręcanie
  w NVIDIA App przestaje działać. Aktualizacja sterownika może to częściowo
  cofnąć - przełącznik pokaże wtedy OFF. Wyłączenie przełącznika przywraca
  poprzednie wartości i odblokowuje też wtyczki zablokowane innym programem.

Do przetestowania na własnym sprzęcie (porównaj LatencyMon przed i po):
- NVIDIA: tryb energii „maksymalna wydajność” (wyższy pobór w spoczynku).
- Tryb MSI przerwań dla karty graficznej, sieci, audio i USB.
- Kompresja pamięci wyłączona (przy 16 GB RAM i więcej).
- Fault Tolerant Heap wyłączony, szybkie uruchamianie wyłączone.
- `Win32PrioritySeparation` = 0x28 (krótkie, równe kwanty czasu dla gry
  i programów w tle; w Tune Mark z obciążeniem w tle 99. percentyl reakcji
  systemu spadł z 1,6 do 1,0 ms, wynik gry bez zmian; starsze wersje
  ustawiały 0x26, czyli to samo co domyślne 2). Pozycja `SystemResponsiveness` została
  wycofana (brak pomiarów korzyści); zmianę zrobioną starszą wersją cofa
  "Przywróć ustawienia Windows" albo naprawa poniżej.
- Dysk NVMe: tolerancja opóźnień 0 ms (dwie pozycje) - dysk po chwili
  bezczynności nie przechodzi w stan oszczędzania, z którego wraca do 15 lub
  100 ms. Opisane w dokumentacji Microsoftu; pomiarów w grach nie ma.
- **Naprawa po programach do "optymalizacji"** (przycisk "Sprawdź"): wykrywa
  ustawienia zmienione przez popularne paczki poprawek, które według
  dokumentacji Microsoftu szkodzą, nic nie robią albo służą do debugowania -
  opcje rozruchu zegara (`useplatformclock`, `useplatformtick`,
  `disabledynamictick`, `tscsyncpolicy`), `NetworkThrottlingIndex`,
  `SystemResponsiveness`, nietypowe `Win32PrioritySeparation`, wyłączone
  zabezpieczenia procesora, wyłączone IPv6 i strojenie TCP. Przywraca wartości
  domyślne dopiero po kliknięciu; poprzednie zapisuje w `repair-backup.json`.
- Multi-Plane Overlay (MPO) wyłączone (`OverlayTestMode` = 5, jak w poprawce
  NVIDIA) - przy migotaniu i przycięciach w grach w oknie bez ramki i przy
  kilku monitorach; nowsze Windows 11 mogą to ignorować; działa po restarcie.

Celowo pominięte: `bcdedit useplatformclock/disabledynamictick` (sprzeczne
wyniki, problemy z myszą) i `NetworkThrottlingIndex` (więcej przerwań).
Większość pozycji wymaga uprawnień administratora.
### Priorytet GPU dla programów w tle podczas gry

Opcja na stronie Power plan, w karcie GPU Power Plan: „Daj grze pierwszeństwo na karcie przed programami w tle”. Gdy działa gra, każdy program w tle dostaje najniższy priorytet karty w harmonogramie GPU systemu Windows, więc gra dostaje kartę jako pierwsza; po zamknięciu gry priorytety wracają. Wymaga włączonego HAGS; Windows, dźwięk oraz programy nagrywające i nakładki nie są ruszane. Zmierzone w Tune Mark z obciążeniem karty w tle: wynik +45% w pełnej rozdzielczości i +34% w oknie 640×360 (tabele na początku tej strony).

### Sprzęt a opóźnienie i zacięcia

Odczyt na stronie System, który niczego nie zmienia. Uruchamia się przy otwarciu strony i zgłasza tylko to, co znajdzie, każdą uwagę z opublikowanym pomiarem: DualSense albo DualShock 4 na kablu USB (odpytywany 250 razy na sekundę: 11,3 ms wobec 6,0 ms przez Bluetooth), pad Xbox przez Bluetooth (12,2 ms wobec 6,5 ms po kablu), ekran podłączony do karty zintegrowanej, gdy gry rysuje karta dedykowana (ok. +2,5 ms i 14–19% mniej FPS), dźwięk przez Bluetooth (ok. 150–200 ms opóźnienia dźwięku) oraz laptop na zasilaczu poza trybem „Najlepsza wydajność”. Pokazuje też resety karty graficznej z ostatnich 30 dni, a na komputerach AMD: firmware fTPM sprzed poprawki przycięć (PA-410), brak albo wyłączenie usługi 3D V-Cache na Ryzenach X3D z dwoma blokami rdzeni i sterownik Radeon z zacięciami opisanymi w notatkach wydań AMD. Uwagi dla AMD opierają się na opublikowanych danych i nie były sprawdzone na sprzęcie AMD.

### Podtrzymywanie rdzenia karty graficznej

Opcja na stronie Power plan, w karcie GPU Power Plan: "Nie usypiaj rdzenia
procesora obsługującego kartę". Sterownik karty wykonuje swoje procedury DPC na jednym
rdzeniu procesora. Gdy ten rdzeń zasypia między przerwaniami, po wybudzeniu
działa wolniej i te same procedury trwają kilka razy dłużej. Po uruchomieniu
gry program sprawdza, który to rdzeń (śledzenie 2 s, administrator), i
uruchamia na nim pustą pętlę o najniższym priorytecie, dopóki gra działa - gra
i inne programy mają przed nią pierwszeństwo. Pomiar na i7-13850HX z RTX 5070:
najdłuższe DPC sterownika pod obciążeniem spadło z 229-280 µs do 113-144 µs, a
w spoczynku liczba DPC dłuższych niż 250 µs z kilkuset do kilku na 30 s. Koszt:
ten jeden rdzeń pokazuje 100 % użycia i pobiera więcej energii. Przeniesienie
przerwań karty na rdzeń E nie dało korzyści (bez podtrzymywania było gorzej).

### Rzadsze odczyty czujników w trakcie gry

Opcja na stronie System (domyślnie włączona): gdy działa wykryta gra, czujniki
są odczytywane co 3 s zamiast co sekundę. Zmierzony koszt odczytu co sekundę na
i7-13850HX to ok. 0,25 ms na sekundę na rdzeń i przerwy do 0,24 ms - za mało na
widoczne przycięcie, ale w grze można go zmniejszyć trzykrotnie. Skutek: wykresy
i krzywe wentylatorów reagują wtedy co 3 s. Po zamknięciu gry odczyt wraca do
1 s w ciągu kilku sekund.

### Błędy sprzętowe (WHEA)

Wiersz na stronie System pokazuje błędy zgłoszone przez sam sprzęt i zapisane
przez Windows w dzienniku System (źródło WHEA-Logger): procesor, pamięć,
magistralę PCI Express. Widać liczbę błędów skorygowanych i krytycznych z
ostatnich 30 dni oraz listę 20 najnowszych z datą, elementem i szczegółami
(rdzeń, urządzenie). Błąd skorygowany nie powoduje awarii, ale oznacza pracę na
granicy stabilności - to wczesny sygnał zbyt mocnego podkręcenia procesora lub
pamięci, zbyt dużego obniżenia napięcia albo słabego połączenia karty. Program
tylko czyta dziennik; nie wymaga administratora i niczego nie zmienia.


## TUNE - Stutter (analizator DPC)

Druga strona zakładki TUNE: prosty odpowiednik LatencyMon bez własnego
sterownika. Mierzy, jak długo sterowniki blokują procesor w procedurach DPC
i obsłudze przerwań (ISR) - to one powodują trzaski dźwięku i przycięcia mimo
wysokiego FPS. Pomiar wymaga administratora i tylko obserwuje system
(systemowe śledzenie ETW: DPC, przerwania, twarde błędy stron); niczego nie
zmienia. Czas pomiaru: od 15 s do 5 min albo bez limitu.

- **Tabela sterowników** od najgorszego: najdłuższe i średnie DPC, liczba
  DPC, najdłuższe ISR, liczba ISR i łączny czas. Zielony do 0,5 ms, żółty do
  1 ms, czerwony powyżej.
- **Ile razy za wolno**: dla każdego sterownika liczba procedur od 0,1, 0,5, 1
  i 2 ms - widać, czy to jednorazowy skok, czy stały problem.
- **Pomiar bez limitu**: włącz, graj i kliknij "Zakończ teraz"; dotychczasowy
  wynik widać na bieżąco. Gdy Windows nie zdąży zapisać części danych, strona
  ostrzega, że wynik może być zaniżony.
- **Kafelki**: najdłuższe DPC, najdłuższe ISR, opóźnienie wybudzenia, twarde
  błędy stron i udział czasu rdzeni w DPC i ISR - każdy z wynikiem
  poprzedniego pomiaru, do porównania po zmianie ustawienia na stronie System.
- **Opóźnienie wybudzenia**: jeden wątek co 1 ms ustawia zdarzenie, drugi (o
  najwyższym priorytecie) mierzy, po jakim czasie dostał procesor. To
  przybliżenie wskaźnika "interrupt to process latency" z LatencyMon, który
  mierzy go własnym sterownikiem jądra - liczby nie będą identyczne.
  Kafelek pokazuje 99. percentyl (99 % wybudzeń nie było wolniejszych), a po
  najechaniu średnią, 99,9. percentyl i maksimum. Tabela sterowników ma też
  kolumnę "DPC 99%". Percentyle są zaokrąglane w górę, najwyżej o 19 %.
- Ocena: dobrze, gdy wszystko trwa poniżej 0,5 ms; uwaga przy pojedynczych
  dłuższych procedurach; źle, gdy procedury od 1 ms się powtarzają (co najmniej
  3 i średnio raz na minutę) albo 99. percentyl wybudzenia sięga 2 ms. Jeden
  skok nie psuje oceny całego pomiaru.
- **Zapisz do pliku**: ostatni pomiar jako tekst i JSON obok programu, z planem
  zasilania oraz wersjami systemu i sterowników.

Mierz w trakcie typowego obciążenia (gra, muzyka) i zmieniaj po jednym
ustawieniu. `tunecenter.exe --dpc-measure` uruchamia 15-sekundowy pomiar od
razu po starcie. `tunecenter.exe --dpc-report wynik.json --secs 30` mierzy bez
okna i zapisuje wynik do pliku (`.json` albo tekst przy innym rozszerzeniu;
wymaga administratora, kod wyjścia 1 oznacza błąd).

### Rdzenie przerwań: karta graficzna, dźwięk, USB i sieć

Karta na stronie Stutter pokazuje, który rdzeń procesora obsługuje kartę graficzną
(zmierzony 2-sekundowym śledzeniem, z uprawnieniami administratora; bez nich
odczyt z rejestru) i który obsługuje każde urządzenie dźwiękowe. Dla dźwięku
przez USB liczy się kontroler USB, do którego podłączony jest DAC lub
słuchawki - to on zgłasza przerwania. Lista obejmuje też kontroler USB z myszą
i klawiaturą oraz połączoną kartę sieciową.

Te same przyciski przenoszą kontroler USB i kartę sieciową, gdy dzielą rdzeń z
kartą graficzną. Przy sieci połączenie znika na kilka sekund; kontroler USB,
którego Windows nie pozwala zrestartować, przechodzi na nowy rdzeń po restarcie
komputera. Karta sieciowa z RSS jest tylko pokazana, bo jej rdzenie wybiera RSS.
Pomiar: po przeniesieniu żadna procedura karty sieciowej nie wykonywała się na
rdzeniu karty graficznej (wcześniej ok. 6000 w 12 s), ale średni ping się nie zmienił.

Gdy dźwięk dzieli rdzeń z kartą graficzną, przycisk "Przenieś dźwięk na rdzeń
N" przypina kontroler dźwięku do innego rdzenia: wpis `Affinity Policy`
urządzenia (`DevicePolicy` = 4 i maska rdzenia, udokumentowany przez
Microsoft) i restart kontrolera. Przy kontrolerze USB podłączone urządzenia
rozłączają się na kilka sekund. Stan sprzed zmiany jest zapisany w ustawieniach
programu; "Cofnij przypisania rdzeni" go przywraca. Kartę graficzną program
przenosi tylko z rdzenia E na P, na Twoje polecenie.
W procesorach hybrydowych przy każdym rdzeniu jest oznaczenie P (wydajny) albo
E (energooszczędny). Dźwięk jest przenoszony na rdzeń P. Gdy samą kartę
graficzną obsługuje rdzeń E, karta pokazuje ostrzeżenie i przycisk "Przenieś
kartę graficzną na rdzeń P" - restartuje on kartę graficzną, więc ekran gaśnie
na kilka sekund, a otwarte gry mogą się zamknąć. Rdzeń karty i jego rodzaj
widać też w trakcie gry przy opcji podtrzymywania rdzenia na stronie Power plan.


Pomiar na i7-13850HX z RTX 5070: wątek o najwyższym priorytecie na rdzeniu
karty graficznej był w spoczynku opóźniony o ponad 0,5 ms 135 razy w 30 s, na
innych rdzeniach 0-1 raz.

## TUNE - FPS (pomiar klatek)

Strona FPS mierzy klatki gry od kliknięcia Start do kliknięcia Stop: średni
FPS, 1% low i 0,1% low (średni FPS z najwolniejszego 1 % i 0,1 % klatek),
najniższy FPS i liczbę zacięć. Zacięcie to klatka co najmniej 3 razy dłuższa
niż typowa klatka gry (i o co najmniej 8 ms), a zawsze klatka od 50 ms - przy
280 klatkach/s próg to ok. 12 ms, przy 144 ok. 21 ms. Przerwy dłuższe
niż sekunda (ekran ładowania, przełączenie okna) nie są liczone jako klatki.

Pod kafelkami jest wykres czasu klatek całego pomiaru: jeden słupek to
najdłuższa klatka w danym odcinku czasu, zacięcia są wyróżnione kolorem, a
przerwy wyszarzone. Po kliknięciu Stop wykres zostaje na stronie do następnego
pomiaru albo do zamknięcia programu; w historii zapisywane są tylko liczby.

Do gry nic nie jest wstrzykiwane: program słucha zdarzeń Windows (ETW) o
wyświetlaniu klatek - DXGI i Direct3D 9 (wywołanie Present w grze) oraz jądra
grafiki DxgKrnl (każda klatka, także Vulkan i OpenGL). Wymaga administratora.
Mierzona jest uruchomiona gra z listy wykrytych gier, a gdy program jej nie
rozpozna - program wyświetlający najwięcej klatek. Nakładki na ekranie gry
nie ma; odczyt na żywo jest w oknie programu.

Każdy zakończony pomiar trafia do historii (plik `tunecenter-fps.json`, 200
najnowszych): data, gra, czas, statystyki i włączone w tym czasie opcje
programu (plan zasilania, rdzenie P, podtrzymywanie rdzenia karty). Kolumna
"Zmiana 1% low" pokazuje różnicę wobec poprzedniego pomiaru tej samej gry;
różnice do około 2 % mieszczą się w rozrzucie między przebiegami. Żeby
porównanie miało sens, mierz to samo miejsce w grze przez minutę lub dłużej i
zmieniaj jedno ustawienie naraz.

Kafelek **Płynność** to średnia różnica czasu między kolejnymi klatkami (w
ms). Pokazuje nierówne tempo klatek, którego nie widać w średnim FPS ani w
1% low: klatki po 4 i 6 ms na zmianę dają 200 FPS, ale płynność 2 ms, a
równe klatki po 5 ms - 0 ms. Mniej znaczy płynniej. W historii obok wartości
jest zmiana wobec poprzedniego pomiaru tej samej gry.

Kafelek **Opóźnienie** (i kolumna w historii):

- w grach z NVIDIA Reflex (biblioteka PCL, np. Call of Duty, Active Matter)
  to **PC Latency** (gdy gra wysyła sygnały wejścia biblioteki), ta sama miara co w NVIDIA FrameView: od sygnału wejścia
  do wstawienia klatki na ekran, bez czasu rysowania obrazu przez monitor.
  W trakcie pomiaru program włącza dostawcę ETW „PCLStatsTraceLoggingProvider”
  ({0D216F06-82A6-4D49-BC4F-8F38AE56EFAB}), a biblioteka gry sama wysyła co
  100-300 ms sygnał wejścia i oznacza klatkę, która go obsłużyła. W podpowiedzi
  jest rozbicie: wejście → początek klatki, początek klatki → Present
  (procesor), Present → ekran (karta, kolejka, kompozycja) i 95. percentyl.
  Gdy gra nie zapisuje chwili wysłania sygnału (np. Call of Duty), czas
  wejście → początek klatki jest szacowany jako pół odstępu między klatkami
  gry i oznaczony jako szacunek;
- w grach z Reflex, które nie wysyłają sygnałów wejścia (np. Active Matter),
  to **klatka → ekran**: od początku symulacji klatki (w grach z Reflex to
  chwila odczytu myszy i klawiatury) do wstawienia jej na ekran, dla każdej
  klatki, ze średnią i 95. percentylem;
- w pozostałych grach to **Present → ekran**: od wywołania Present do
  wstawienia klatki na ekran (Win32k, stan tokenu „InFrame”; najnowsza klatka
  oddana przed tą chwilą). Zmieniają to m.in. Low Latency, limit FPS, V-Sync
  i tryb okna.

W pełnym ekranie wyłącznym chwilę wyświetlenia program łączy, jak PresentMon,
z paczki Present gry i przerwania VSync z tym samym numerem wysyłki (DxgKrnl).
Historia porównuje opóźnienie z poprzednim
pomiarem tej samej gry tą samą miarą.

Pod kafelkami program pokazuje też:

- **kolejkę klatek i ogranicznik** - czas spędzony przez grę w wywołaniu
  Present (ponad pół klatki: limit FPS albo V-Sync poza grą, który czeka już
  po odczycie myszy) i czekanie klatki między Present a ekranem (co najmniej
  dwie klatki przy karcie zajętej cały czas: pełna kolejka; w grze z Reflex -
  „Reflex wygląda na wyłączony”, bo znaczniki są wysyłane także przy
  wyłączonym Reflex),
- **zmienne odświeżanie (VRR)** - czy klatki wolniejsze niż odświeżanie
  trafiały na ekran w dowolnej chwili (G-SYNC / FreeSync albo wyłączony V-Sync,
  wtedy z rwaniem obrazu), czy na pełne odświeżenia, oraz ile klatek było
  szybszych niż odświeżanie,
- **generowanie klatek** - w grach z Reflex: ile klatek liczy sama gra wobec
  tych na ekranie (DLSS Frame Generation, Smooth Motion); porady o kolejce
  liczą się wtedy od klatek gry,
- **kopiowanie obrazu między kartami** - gdy Windows zgłosi tryb hybrydowy
  (laptop bez przełącznika MUX, monitor w złączu płyty),
- **filtr dysku blokujący szybki odczyt (BypassIO)** - antywirus,
  szyfrowanie albo Intel RST spowalnia gry z DirectStorage,
- **monitor pośredni** (DisplayLink, ekrany wirtualne Parsec, Sunshine,
  spacedesk), **gra w trybie wydajności (EcoQoS)** i **znane błędy
  zainstalowanego sterownika karty** z notatek do wydań NVIDIA i AMD.

Wiersz **Obraz** mówi, jak klatki gry trafiały na ekran (zdarzenia Windows
o ramkach pulpitu, Win32k i DxgKrnl): **bezpośrednio** (flip niezależny -
bez kompozycji pulpitu, najmniejsze opóźnienie, działa G-SYNC/FreeSync),
**pełny ekran wyłączny**, **przez kompozycję pulpitu** (Windows składa klatkę
z resztą pulpitu - zwykle o klatkę większe opóźnienie i często bez G-SYNC)
albo **kopia przez pulpit** (starszy model wyświetlania), z udziałem każdego
trybu w klatkach i liczbą klatek odrzuconych bez wyświetlenia. Gdy ponad
połowa klatek szła przez pulpit, wiersz jest wyróżniony, a podpowiedź mówi,
co pomaga (pełny ekran albo okno bez ramek, zamknięcie nakładek rysowanych
nad grą, „Optymalizacje dla okien” dla starszych gier DirectX 11). W historii
ma kolumnę "Obraz".

### Podpowiedź limitu FPS

Każdy pomiar zapisuje też średnie obciążenie karty graficznej. Gdy karta pracowała na 95% lub więcej, a gra nie używa NVIDIA Reflex, nad historią pojawia się rada: włącz Reflex w grze albo ustaw limit ok. 5% poniżej średniego FPS. Przy karcie obciążonej w pełni klatki czekają w kolejce i opóźnienie rośnie.

### Przyczyny zacięć

W trakcie pomiaru program zbiera też zdarzenia tła i dla każdego zacięcia
sprawdza, co działo się w systemie w tej samej
chwili. Wynik to przyczyna prawdopodobna - program niczego w grze nie zmienia:

- **kompilacja shaderów** - gra czytała albo zapisywała pamięć podręczną
  shaderów sterownika karty (NVIDIA DXCache/GLCache, D3DSCache, foldery AMD i
  Intel) albo - w grach Direct3D 12 - tworzyła potoki graficzne przez co
  najmniej 5 ms i 20 % czasu klatki,
- **brak pamięci karty** - sterownik przenosił zasoby gry z pamięci karty
  graficznej do RAM,
- **dziennik Windows (źródło i numer)** - w chwili zacięcia (do 250 ms obok)
  Windows zapisał ostrzeżenie albo błąd: błąd sprzętowy WHEA, sterownik karty
  graficznej (nvlddmkm, amdkmdag, Display), dysk lub system plików (disk,
  stornvme, storahci, Ntfs), brak pamięci albo awaria lub zawieszenie programu,
- **karta graficzna zajęta przez program (nazwa)** - inny program pracował na
  tym samym silniku karty co gra przez co najmniej 4 ms i 30 % czasu klatki
  (zdarzenia DxgKrnl o kolejkach karty). Pomaga najniższy priorytet karty dla
  programów w tle (TUNE > Power plan),
- **reset karty graficznej** - karta przestała odpowiadać i Windows uruchomił
  jej sterownik od nowa (TDR),
- **Windows zapisywał zrzut pamięci** - po błędzie sterownika Windows
  zatrzymał wszystkie rdzenie; dziennik podaje, na ile milisekund,
- **zmiana trybu ekranu** i **gra przebudowała obraz** - rozdzielczość,
  odświeżanie, pełny ekran, rozmiar okna,
- **przejście do okna (nazwa)** - aktywne okno przeszło z gry do innego
  programu albo z powrotem,
- **urządzenie (nazwa)** - Windows podłączał albo odłączał urządzenie albo
  jego sterownik blokował obsługę urządzeń,
- **dysk przestał odpowiadać** - Windows zapisał przekroczony czas odpowiedzi
  albo reset dysku (Storport),
- **sterownik (nazwa pliku)** - procedury DPC/ISR zajęły procesor na co
  najmniej 2 ms i 20 % czasu klatki; wskazywany jest sterownik z największym
  udziałem,
- **skanowanie antywirusa** - antywirus Windows skanował przez co najmniej
  5 ms i 20 % czasu klatki albo proces antywirusa (także innego producenta)
  zajmował co najmniej pół rdzenia,
- **brak pamięci RAM / wirtualnej** - co najmniej 10 twardych błędów stron,
  gdy wolnego RAM było poniżej 5 % albo pamięć wirtualna (RAM + plik
  stronicowania) była zajęta w co najmniej 95 %, albo kompresja pamięci
  Windows zajmowała co najmniej pół rdzenia,
- **stronicowanie pamięci** - co najmniej 30 twardych błędów stron,
- **długi odczyt z dysku** - pojedynczy odczyt zlecony przez grę trwał co
  najmniej 8 ms i 20 % czasu klatki (dysk talerzowy, zapełniony albo
  przegrzany SSD, dysk zajęty przez inny program),
- **doczytywanie z dysku** - gra przeczytała co najmniej 4 MB,
- **odczyt czekał w kolejce Windows** - odczyt trwał co najmniej 8 ms, ale sam
  dysk zajął najwyżej trzecią część tego czasu,
- **wczytywanie gotowych shaderów** - gra tworzyła potoki graficzne, ale według
  Direct3D 12 wszystkie shadery były już w pamięci podręcznej (gdy Direct3D
  nie podaje wyniku szukania, zostaje "kompilacja shaderów"),
- **stał cały komputer** - przez co najmniej 30 % klatki na żadnym rdzeniu nic
  się nie działo; program nikogo wtedy nie obwinia,
- **przerwa w sieci** - w trakcie pomiaru program co 250 ms pyta router, czy
  odpowiada (zwykły ping w sieci domowej); zacięcie przypadło na co najmniej
  dwa kolejne pytania bez odpowiedzi (albo do 1,5 s po nich) albo gra w ciągu
  sekundy co najmniej dwa razy wysłała pakiety ponownie. Gra online potrafi
  wtedy stanąć mimo płynnych klatek, więc przerwy są też pokazane osobno,
- **sama gra** - nic spoza gry nie tłumaczy zacięcia, a wątek oddający klatki
  liczył przez co najmniej 60 % klatki albo co najmniej połowę klatki czekał
  na inny wątek tej samej gry,
- **gra czekała na (nazwa)** - jak wyżej, ale wątek gry obudził dopiero inny
  program,
- **Windows zabrał grze pamięć RAM** - gra straciła naraz co najmniej 256 MB i
  jedną piątą pamięci, choć sama jej nie zwolniła (np. programy "czyszczące
  RAM"),
- **porządkowanie pamięci karty** - Windows przenosił dane w pamięci karty
  graficznej co najmniej 5 razy częściej niż zwykle w tym pomiarze,
- **zapis na dysk** - gra zapisała co najmniej 256 KB,
- **program (nazwa pliku)** - procesor był zajęty w co najmniej 80 %, a inny
  program niż gra zużywał co najmniej 20 % całego procesora,
- **dławienie termiczne procesora** - Intel zgłaszał ograniczenie z powodu
  temperatury (PROCHOT, temperatura rdzeni albo układu zasilania), a w
  procesorze AMD temperatura Tctl była przy swoim limicie,
- **limit mocy procesora (nazwa)** - procesor pracował na limicie mocy albo
  prądu: Intel PL1, PL2 lub ICC/VR, AMD PPT, TDC lub EDC (co najmniej 98 %
  limitu),
- **ograniczenie procesora** - Windows zgłosił, że firmware ograniczał
  szybkość procesora, a program nie ustalił powodu,
- **program w tle (nazwa)** - w czasie klatki pracował (co najmniej 5 %
  rdzenia) program znany z powodowania zacięć: oprogramowanie RGB, peryferiów
  i płyt głównych (m.in. Corsair iCUE, ASUS Armoury Crate i Aura, Logitech
  G HUB, Razer Synapse, SteelSeries GG, NZXT CAM, SignalRGB, OpenRGB, MSI
  Center, GIGABYTE Control Center, ASRock Polychrome, Wallpaper Engine),
  monitorowanie sprzętu (HWiNFO, AIDA64, MSI Afterburner i RTSS, Ryzen
  Master, FanControl), nagrywanie i nakładki (NVIDIA Overlay i ShadowPlay,
  AMD Software i ReLive, OBS, Medal, Overwolf, Discord), launchery
  (przeglądarka Steam, Epic, EA, Ubisoft, GOG, Battle.net, Riot, Xbox),
  ukryte aplikacje WWW (WebView2, Widżety) albo kompilacja shaderów Steam
  w tle. Programy RGB i monitorujące mało zajmują procesor, ale czytają
  czujniki przez wolne magistrale (SMBus, kontroler płyty) i wstrzymują
  rdzeń gry. To najsłabszy ślad, więc wskazywany jest dopiero wtedy, gdy nic
  innego nie tłumaczy zacięcia,
- **gra wczytała (plik DLL)** - w trakcie klatki gra wczytała bibliotekę
  (blokada wczytywania, odczyt z dysku, sprawdzenie przez antywirus),
- **(program) skanował urządzenia** - program otworzył w trakcie klatki co
  najmniej 5 urządzeń HID (pady, myszy), np. Steam Input,
- **obraz gry przeszedł przez pulpit / wrócił na ekran bezpośrednio** - klatki
  gry zmieniły drogę na ekran (flip niezależny albo kompozycja pulpitu), zwykle
  przez powiadomienie, regulację głośności, Game Bar albo nakładkę,
- **uruchomił się (program, zadanie)** - program uruchomiony do 2 s przed
  zacięciem zajmował co najmniej ćwierć rdzenia; gdy uruchomił go Harmonogram
  zadań, w nawiasie jest nazwa zadania (np. skan Defendera, konserwacja),
- **karta zwolniła** - sterownik NVIDIA zgłosił hamulec zasilania (zasilacz
  albo złącze karty), limit temperatury albo spowolnienie sprzętowe (odczyt
  co pół sekundy; sam limit mocy karty to zwykła praca i nie jest liczony),
- **gruby zegar Windows (15,6 ms)** - główny wątek gry spał (zwykle
  ogranicznik FPS gry) i obudził się po czasie bliskim 15,6 ms lub jego
  wielokrotności,
- **gra czekała na kartę** - główny wątek gry czekał co najmniej pół klatki
  na przerwanie, a karta liczyła w tym czasie klatkę gry,
- **V-Sync: czekanie na odświeżenie** - gra szła równo z odświeżaniem ekranu,
  a długa klatka to prawie dokładnie wielokrotność okresu odświeżania,
- **długa praca karty nad klatką** - karta liczyła klatkę gry przez co
  najmniej 70 % zacięcia,
- **pulpit Windows (DWM) spóźnił się** - klatki gry szły przez kompozycję, a
  kompozytor pulpitu zgłosił spóźnienie,
- **mysz o bardzo wysokiej częstotliwości** - wątek gry liczył przez większość
  klatki, a Windows odczytywał mysz co najmniej 4000 razy na sekundę,
- **wątek gry na rdzeniach E** - główny wątek gry pracował co najmniej pół
  klatki, w większości na rdzeniach energooszczędnych,
- **sama gra: logika / wysyłanie renderowania, Present (Reflex)** - w grach z
  NVIDIA Reflex etap klatki, który zajął co najmniej pół zacięcia,
- **gra zamrożona przez inny program**, **obniżony priorytet procesora / dysku
  / pamięci gry** - zdarzenia procesów Windows,
- **migawka dysku (VSS) wstrzymała zapisy** - punkt przywracania, kopia,
  instalator,
- **zmiana urządzenia dźwięku** - np. słuchawki Bluetooth w trybie z
  mikrofonem; silnik dźwięku gry przebudowuje się do 300 ms,
- **firmware ACPI: metoda (nazwa)** - kod BIOS-u wykonywany co najmniej 2 ms
  (zdarzenia ACPI wysyła głównie część laptopów),
- **sterownik przydzielał pamięć RAM**, **reset / budzenie urządzenia USB**,
- **Windows obciął grze pamięć karty** - wcześniejszy objaw niż brak VRAM,
- **przechwytywanie ekranu**, **skanowanie Wi-Fi** (gdy była przerwa w sieci),
- **program uruchomił śledzenie zdarzeń**, **(program) zmienił plan
  zasilania**, **oszczędzanie energii Windows**,
- **ograniczenie procesora przez firmware** (temperatura, BIOS, platforma) i
  **strefa termiczna ACPI chłodzi** - w chwili startu ograniczenia,
- **przerwanie przeniesione na inny rdzeń**, **zmiana profilu procesora** -
  słabe ślady, wskazywane na końcu,
- **zrzut pamięci na żywo** (Windows zatrzymuje wszystkie rdzenie, z kodem
  błędu, np. 141 - karta), **odbudowa trybów ekranu**, **zmiana warstw MPO**,
  **pulpit zmienił odświeżanie albo urządzenie**,
- **odśmiecanie pamięci gry (.NET)** - gry na MonoGame/FNA i podobnych,
- **blokada sterownika karty** - gra czekała, a inny program (z nazwą) ją
  trzymał; **karta nie przełączyła się na czas na grę** (wywłaszczanie),
- pamięć karty: **przenoszenie danych do pamięci karty** (MakeResident, też
  „ponad budżet”), **pamięć karty zapełniona przez grę** (95 % budżetu),
  **gra przydzielała pamięć karty** (64 MB albo 32 przydziały w klatce),
  **Windows porządkował pamięć karty**,
- **sprawdzanie podpisu biblioteki**, **gra czekała na zapis rejestru**,
  **urządzenie PnP** (wykrywanie, start, reset - z nazwą),
- **zaparkowane rdzenie procesora** - doprecyzowuje czekanie na procesor,
- Direct3D 12: **długie wysyłanie poleceń do karty**, **sterownik pracował w
  tle dla gry**; **Present czekał na zwolnienie bufora**; **sterownik
  wstrzymał klatkę** (generowanie klatek NVIDIA),
- **przyczyna z logu silnika gry** - Unity Player.log i Unreal Saved\Logs
  (zwalnianie zasobów, czekanie na wczytanie, tworzenie potoku); program
  tylko czyta log,
- **pamięć podręczna shaderów Windows pełna** (zamiast „kompilacja shaderów”),
- **zapytanie WMI** - program (z nazwą) odpytywał Windows o czujniki; słaby
  ślad,
- **blokada interfejsu Windows** (UserCrit) - gra czekała, a inny program
  (z nazwą, zwykle właśnie zamykany) ją trzymał,
- **gra czekała na DNS** (z nazwą serwera), **serwer gry przestał
  odpowiadać** (gra wysyłała, nic nie przychodziło, router odpowiadał),
- przy wolnym odczycie: **dysk wykonywał TRIM** (duże usuwanie), **dysk blisko
  przegrzania** (2 °C od progu ostrzegawczego), **plik gry w folderze
  OneDrive**,
- **karta w niskim stanie zasilania** - długa klatka karty albo czekanie na
  kartę tuż po niskim stanie (P5 i niżej) lub niskim zegarze pamięci;
  nagrywanie w tle przez Xbox Game Bar i NVIDIA Container są na liście
  programów w tle,
- **urządzenie budziło się z oszczędzania energii** (z nazwą), przy wolnym
  odczycie **dysk budził się z oszczędzania energii**, **dysk talerzowy
  rozpędzał się po uśpieniu**, **sterownik dysku wstrzymał dysk**,
- **podłączono / odłączono ładowarkę** (laptop), **karta zmieniała stan
  zasilania**, **(program) włączył ochronę HDCP** (np. Netflix na drugim
  monitorze), **aktualizacja Secure Boot** (zadanie Windows zapisujące
  zmienne UEFI),
- **Wi-Fi 2,4 GHz i Bluetooth dzielą pasmo** (przy przerwie w sieci),
  **wątek gry przeskakiwał między blokami rdzeni** (Ryzen z dwoma CCD),
  **moduł zabezpieczeń** (bankowość), a na liście programów w tle Dell
  SupportAssist, Nahimic, Tencent ACE i Microsoft PC Manager,
- **nieustalona** - nic z powyższych; zwykle sama gra albo zajęty procesor.

Zajęcie procesora przez programy, pamięć i powód ograniczenia procesora
program odczytuje co pół sekundy, więc wskazują one stan z okolic zacięcia, a
przyczyny związane z procesorem wygrywają dopiero wtedy, gdy nie ma bliższej.
Powód ograniczenia procesora pochodzi z rejestru 0x64F procesora Intel albo z
tabeli PM i temperatury Tctl procesora AMD (PawnIO, tylko odczyt); limity
PPT, TDC i EDC są rozpoznawane tylko dla wersji tabeli PM potwierdzonych na
sprzęcie. Bez PawnIO zostaje ogólne "ograniczenie procesora".

Pod nazwą mierzonego programu jest silnik gry rozpoznany po plikach w jej
folderze (Unreal Engine, Unity, Source 2 i pozostałe silniki znane ze strony
kompilacji shaderów), najmniejsza ilość wolnego RAM i największe zajęcie
pamięci wirtualnej. Silnik trafia też do podpowiedzi przyczyn - z opisem
zacięć typowych dla Unreal Engine i Unity. Wiersz "Dziennik Windows" wymienia
wszystkie ostrzeżenia i błędy z wymienionych wyżej źródeł zapisane w trakcie
pomiaru, także te, które nie trafiły w żadne zacięcie; w historii mają osobną
kolumnę.

Wiersz pod kafelkami i kolumna "Nakładki i programy w tle" w historii
pokazują też:

- **nakładki w grze** - biblioteki nakładek i przechwytywania obrazu, które
  wczytały się do gry, często także przy nakładce wyłączonej w ustawieniach
  programu: Steam (nakładka i warstwy Vulkan, Fossilize), Discord, EA app /
  Origin, Epic Online Services, Ubisoft Connect, GOG Galaxy, Overwolf, OBS,
  RivaTuner (RTSS), przechwytywanie NVIDIA, AMD ReLive i AMD Software,
  narzędzia DualSense. Program czyta listę bibliotek gry co 10 s (także
  nakładki dołączone w trakcie gry) i niczego w grze nie zmienia. Gry
  chronione przez anty-cheat zwykle ukrywają tę listę - wtedy wiersz mówi to
  wprost,
- **Steam Fossilize w każdej klatce** - Steam w części uruchomień każe
  warstwie Vulkan zapisywać użycie potoków w każdej klatce
  (`STEAM_FOSSILIZE_PIPELINE_USE_DUMP_PATH` w środowisku gry), co obniża
  1% low,
- **obce biblioteki bez podpisu** - biblioteki DLL wczytane do gry spoza
  jej folderu i spoza Windows, które nie mają ważnego podpisu cyfrowego
  (sprawdzanego bez łączenia z siecią, każda raz): zwykle mody, wtyczki
  nagrywania albo programy wstrzykujące się do gier, rzadziej szkodliwe
  oprogramowanie; podpowiedź podaje ich pełne ścieżki,
- **w tle** - wszystkie programy z powyższej listy, które działały w trakcie
  pomiaru, nawet jeśli nie trafiły w żadne zacięcie.

Gdy zacięcia wracają w równych odstępach, program o tym pisze, np. "Zacięcia
powtarzają się co 60 s (5 razy)". Równy odstęp wskazuje na zegar: najczęściej
program w tle, zadanie systemu albo regularny zapis samej gry. Jeśli większość
tych zacięć ma wspólną przyczynę, program ją podaje. Potrzebne są co najmniej
cztery takie zacięcia, więc przy odstępie 60 s pomiar musi trwać kilka minut.

Osobno liczone są przerwy w dźwięku samego urządzenia audio i to, ile z nich
wypadło razem z zacięciem obrazu. Gdy zacina się jedno i drugie, zaciął się
cały system, a nie sama gra.

Nad przyciskami strony FPS program pokazuje też dyski, które w ostatniej dobie
miały operacje dłuższe niż 128 ms: ile ich było i ile trwała najdłuższa.
Windows sam zapisuje takie podsumowanie mniej więcej co godzinę.

Przyczyny widać pod kafelkami w trakcie pomiaru i w kolumnie "Przyczyny
zacięć" historii; podpowiedź przy każdej wyjaśnia, co oznacza i co może pomóc.
Kompilację shaderów program rozpoznaje pewnie tylko wtedy, gdy plik pamięci
podręcznej został otwarty już w trakcie pomiaru - najlepiej kliknąć Start
przed uruchomieniem gry.

### Rdzenie P albo jeden blok rdzeni dla gry

Na procesorach z kilkoma blokami rdzeni o osobnej pamięci L3 (np. Ryzen
z dwoma CCD) ta sama opcja przypisuje grę do pierwszego bloku - w modelach
X3D to blok z 3D V-Cache - bo wątek przenoszony między blokami traci dane
z pamięci podręcznej. Sterownik chipsetu AMD robi podobną rzecz parkowaniem
drugiego bloku, więc nie potrzeba obu naraz. Wariant dla bloków rdzeni nie
był jeszcze sprawdzony na sprzęcie AMD.

Opcja na stronie Power plan (procesory hybrydowe i z kilkoma blokami rdzeni,
domyślnie wyłączona):
procesy uruchomionej gry dostają do dyspozycji tylko rdzenie wydajne (P).
Program używa zestawów procesorów Windows (CPU Sets,
`SetProcessDefaultCpuSets`), więc po zamknięciu gry albo wyłączeniu opcji nic
nie zostaje. Pomaga w grach, których wątki Windows przenosi na rdzenie E; w
innych nic nie zmienia albo szkodzi, dlatego warto zmierzyć na stronie FPS
przed i po. Gra chroniona przez anticheat może odrzucić zmianę - strona
pokazuje wtedy liczbę odrzuconych procesów.

### Sprawdzanie wydajności procesora co 1 ms

Pozycja na stronie System w grupie "Do przetestowania": odstęp, w jakim
Windows ocenia obciążenie i decyduje o taktowaniu oraz rozdziale wątków
(ustawienie planu zasilania PERFCHECK, domyślnie 30 ms). Zgłaszane przez
graczy CS2 jako poprawa 1% low na procesorach z rdzeniami P i E; nie ma
niezależnych pomiarów.

## TUNE - Fast Load (32GB RAM+)

Trzecia strona zakładki TUNE. Wczytuje pliki gry do wolnej pamięci RAM, zanim
ją uruchomisz - gra dostaje je potem z pamięci zamiast z dysku. To zwykły
odczyt plików: Windows zostawia przeczytane dane w pamięci podręcznej. Pliki
gry nie są zmieniane i nic nie jest do niej wstrzykiwane.

- Lista wszystkich wykrytych gier: rozmiar danych (bez filmów i
  instalatorów), dysk (NVMe / SATA SSD / HDD) i gotowość do DirectStorage.
- **DirectStorage**: program sprawdza, czy gra ma `dstorage.dll` (i w jakiej
  wersji), czy leży na dysku NVMe i czy Windows pozwala tam na BypassIO
  (pytanie `FSCTL_MANAGE_BYPASS_IO`, tylko odczyt). GOTOWA = pełna szybkość;
  BEZ BYPASSIO i WOLNY DYSK mają w podpowiedzi przyczynę. DirectStorage nie
  da się dodać do gry z zewnątrz - musi go używać sama gra.
- **Wczytaj do RAM**: z paskiem postępu i przyciskiem zatrzymania. Program
  zostawia zapas pamięci dla systemu (1/8 RAM, co najmniej 4 GB); gra większa
  niż limit wczytuje się częściowo.
- **Ucz** (wymaga administratora): zapisuje, które fragmenty plików gra
  faktycznie czyta - systemowym śledzeniem ETW (dostawca
  Microsoft-Windows-Kernel-File), sama obserwacja. Kliknij, uruchom grę,
  wczytaj poziom, zagraj chwilę i zamknij grę. Od tej pory wczytywane są
  tylko te dane (z dokładnością do 1 MB); kolejne sesje uzupełniają profil.
  Gdy profil nie mieści się w limicie, zostają fragmenty czytane w
  największej liczbie sesji. Profile są w pliku `tunecenter-fastload.json`.
- **Trzymaj w pamięci**: po wczytaniu program trzyma dane gry we własnej
  pamięci (zmapowane pliki), więc Windows nie usuwa ich przy zwykłej pracy.
  Zwalnia je przycisk Zwolnij, zamknięcie gry, zamknięcie programu albo
  spadek dostępnej pamięci poniżej 2 GB. Trzymana gra nie zaktualizuje się
  do czasu zwolnienia.
- **Po starcie**: zaznaczone gry wczytują się same 2 minuty po uruchomieniu
  programu (tylko od 32 GB RAM, bez trzymania w pamięci).

Ograniczenia: przyspiesza się tylko odczyt z dysku - rozpakowywanie danych
na procesorze trwa tyle samo, więc na szybkim NVMe zysk jest mały, a
największy na SATA i HDD. Gry z DirectStorage albo odczytem niebuforowanym
omijają pamięć podręczną Windows i nie zyskują.

### Dodawanie gry plikiem .exe

Przycisk „Dodaj grę” przyjmuje plik .exe gry, której nie ma na liście (gra spoza sklepów, mod z własnym plikiem, wersja z płyty). Program ustala folder gry tak samo jak Shader compilation i dopisuje grę do listy; dalej można wczytać cały folder albo zapisać, co gra czyta. Gry dodane ręcznie mają przycisk „Usuń”, a lista jest wspólna z Shader compilation.

## TUNE - OSD

Własna nakładka z odczytami na ekranie gry. Pokazuje się sama, gdy działa gra
z listy zainstalowanych gier, i znika po jej zamknięciu. To zwykłe okno
Windows zawsze na wierzchu, przepuszczające kliknięcia - do gry nic nie jest
wstrzykiwane. Działa w grach w oknie i w pełnym ekranie bez ramki; w wyłącznym
pełnym ekranie (starsze gry) nie jest widoczna. Po przejściu do innego okna
(Alt+Tab) nakładka znika i wraca razem z grą.

- **Odczyty** (każdy można wyłączyć): FPS, 1% low (z ostatnich kilku minut
  gry), liczba zacięć od uruchomienia gry, użycie rdzenia GPU, temperatura
  GPU, zajęta pamięć GPU, temperatura CPU i DLSS, gdy gra go używa. FPS,
  1% low i zacięcia pochodzą z tego samego pomiaru co strona FPS (wymaga
  uprawnień administratora); pomiar uruchomiony przez nakładkę nie trafia do
  historii.
- **DLSS** pokazuje się sam, bez żadnego skrótu, gdy gra wczytała
  bibliotekę DLSS (czyli po włączeniu DLSS w jej ustawieniach): wersja
  biblioteki faktycznie wczytanej przez grę - także nowszej kopii, którą
  podmienia sterownik NVIDIA (pliki w `NVIDIA\NGX\models`) - a obok FG
  (generowanie klatek) i RR (Ray Reconstruction), gdy są włączone. Gry
  z anti-cheatem ukrywają listę bibliotek - wtedy pokazywana jest wersja
  z pliku w folderze gry.
- **Układ**: kolumna (wiersze w rogu ekranu) albo pasek (jeden wiersz przy
  krawędzi), cztery rogi ekranu, wielkość tekstu 12-36 px. Strona pokazuje
  podgląd, a przycisk "Pokaż próbkę na ekranie" wyświetla nakładkę z
  przykładowymi danymi na 5 sekund.
- **Skrót klawiszowy** działający w całym systemie, także w grze i przy oknie
  programu w zasobniku: pokaż / ukryj nakładkę. Litera lub cyfra wymaga Ctrl albo Alt; bez modyfikatora można użyć
  F1-F12, Insert, Delete, Home, End, Page Up, Page Down. Gdy skrót zajął inny
  program, strona to pokazuje.
- **Wskaźnik DLSS sterownika** (włączany polem wyboru na stronie OSD; dodaje
  ustawienie wstępne i rozdzielczość renderowania) rysuje sam sterownik. Zmiana wymaga uprawnień
  administratora; gra może odczytywać to ustawienie tylko przy uruchomieniu -
  wtedy zmiana jest widoczna po ponownym uruchomieniu gry.
- **Drugi ekran - tablet lub telefon po USB** (na dole strony OSD, domyślnie
  wyłączony): program udostępnia swoje odczyty (FPS, 1% low, zacięcia, DLSS, Reflex,
  temperatury, moc, zegary, wentylatory) urządzeniu z Androidem podłączonemu
  kablem. Serwer słucha tylko na tym komputerze (127.0.0.1); program sam
  ustawia na podłączonych urządzeniach `adb reverse`, więc nie trzeba Wi-Fi.
  Potrzebny jest `adb.exe` (Android SDK Platform Tools, folder
  `platform-tools` obok programu albo w PATH) i debugowanie USB na tablecie.
  Na tablecie: aplikacja Tune Center Screen (folder `android/`) albo
  przeglądarka pod adresem `http://localhost:47800/`. Co pokazać, wybiera się
  na urządzeniu. Klatki są mierzone także bez nakładki, tylko gdy urządzenie
  jest połączone.

### Panel na biurku - ekran ESP32 5" (USB)

Osobny ekran dotykowy na biurko: Elecrow CrowPanel Advance 5.0 (ESP32-S3,
800x480), podłączony kablem USB. Włącza się go na dole strony OSD, domyślnie
jest wyłączony.

- **Odczyty**: dwa duże pola z wykresem i cztery małe. Co pokazać, własny
  podpis i próg ostrzeżenia wybiera się na stronie OSD. Na liście jest też
  moc z gniazdka Tuya sparowanego w zakładce POWER (cały zestaw podłączony do
  gniazdka); zmienia się rzadziej niż temperatury.
- **Wentylatory i profile**: dotykiem można zmienić profil wentylatorów
  (trzy przyciski) i obroty trzech wentylatorów. Obroty ustawione na ekranie
  nie zmieniają zapisanych profili i mają działać tylko do zmiany profilu,
  odłączenia ekranu albo zamknięcia programu. **Sterowanie wentylatorami
  z panelu nie było jeszcze sprawdzone na sprzęcie** - po pierwszym użyciu
  sprawdź obroty w zakładce FAN.
- **Czerwony ekran**: gdy procesor, karta graficzna, dysk, pamięć albo płyta
  osiągnie 90 °C (próg można zmienić albo wyłączyć), cały ekran robi się
  czerwony i podaje nazwę podzespołu. Zwykły wygląd wraca 5 °C niżej.
- **Ograniczenia**: układów płyty tylko do odczytu (np. Nuvoton NCT6683D) nie
  da się sterować, więc bez innego wentylatora przyciski profili i obrotów
  nie działają. Temperatury procesora i płyty oraz wentylatory płyty wymagają
  PawnIO i uprawnień administratora.

**Gotowy firmware i instrukcja krok po kroku:
[Tune Center ESP32 OSD](https://github.com/Atimaniac/tune-center-esp32-osd)** - wgrywanie
przez przeglądarkę, bez instalowania narzędzi.

**Wgranie firmware ze źródeł** (raz, a potem po zmianach w folderze
`firmware/panel`):

1. Zainstaluj sterownik USB CH340 (wch.cn) i
   [PlatformIO Core](https://docs.platformio.org/en/latest/core/installation/).
2. Podłącz panel i sprawdź numer portu COM w Menedżerze urządzeń
   (USB-SERIAL CH340K).
3. Zamknij Tune Center albo wyłącz w nim panel - port może mieć otwarty tylko
   jeden program.
4. W folderze repozytorium uruchom, wpisując swój port:

   ```
   pio run -d firmware/panel -t upload --upload-port COM5
   ```

   Pierwsze budowanie pobiera narzędzia ESP32 i trwa kilka minut.
5. Uruchom Tune Center i zaznacz **Używaj panelu** na stronie OSD.

Ekran można sprawdzić bez programu: `python firmware/panel/symulator.py COM5`
(wymaga `pyserial`) wysyła przykładowe dane, a z opcją `--alarm` pokazuje też
czerwony wygląd.

### Pip-Boy 3000 Mk V (USB)

Odczyty na ekranie repliki Pip-Boya firmy The Wand Company, w jego stylu.
Włącza się to na dole strony OSD, domyślnie jest wyłączone.

- **Zakładki**, zmieniane górnym pokrętłem: GRA (FPS, 1% low, temperatura
  i użycie procesora i karty), KARTA i SYSTEM (do sześciu odczytów na każdej,
  wybieranych na stronie OSD). W stopce są dwa wybrane odczyty i godzina.
  Klatki są mierzone tak jak dla nakładki, także gdy jest ukryta, i wymagają
  uprawnień administratora.
- **Podłączenie**: podłącz Pip-Boya kablem USB, włącz go i zaznacz **Używaj
  Pip-Boya**; port program znajduje sam. Ekran programu zastępuje to, co
  Pip-Boy akurat pokazuje.
- **Powrót do menu**: wciśnij lewe pokrętło. Odczyty wracają po ponownym
  podłączeniu kabla albo po naciśnięciu **Pokaż na Pip-Boyu**. Zamknięcie Tune
  Center też przywraca menu, a gdy program przerwie pracę nagle, po 5 sekundach
  pojawia się napis „BRAK SYGNALU”.
- **Sterowanie z Pip-Boya** (osobna opcja, domyślnie wyłączona) dodaje
  zakładkę STEROWANIE, na którą przenosi też lewe pokrętło: obrót wybiera
  profil wentylatorów albo wentylator, wciśnięcie zatwierdza. Do menu Pip-Boya
  wraca wtedy ostatnia pozycja na liście. Przy wentylatorze pierwsze wciśnięcie
  włącza zmianę obrotów, a drugie je ustawia. Przycisk PLAY
  dostaje działanie wybrane na stronie OSD: następny lub poprzedni
  profil, start i stop pomiaru FPS albo włączenie i wyłączenie OSD w grze.
  Ustawione tak obroty nie zmieniają zapisanego profilu i obowiązują do zmiany
  profilu, zamknięcia ekranu albo odłączenia Pip-Boya. Gdy gra radio Pip-Boya,
  PLAY steruje radiem.
- **Ograniczenia**: ekran działa tylko w pamięci Pip-Boya, na jego kartę SD
  i do firmware nic nie jest zapisywane. Sprawdzone na firmware 1.24. Czcionki
  Pip-Boya nie mają polskich liter, więc nazwy są bez ogonków.

### NVIDIA Reflex w OSD

Wiersz REFLEX, rozpoznawany po znacznikach, które gra wysyła do systemu (do gry nic nie jest wstrzykiwane): `1` to zwykły Reflex, `2 Frame Warp` pokazuje się tylko wtedy, gdy Reflex 2 Frame Warp faktycznie pracuje, `brak` - gra nie wysyła znaczników. Obok jest wersja biblioteki Streamline, którą gra naprawdę uruchamia. Gra wysyła znaczniki także przy Reflex wyłączonym w jej opcjach, więc `1` znaczy, że gra ma Reflex.

## TUNE - Power plan

**Tryb wydajności Windows zdejmowany z gry** (strona Power plan, domyślnie włączone): Windows 11 albo użytkownik może nałożyć na proces gry tryb wydajności (Efficiency Mode, zielony listek w Menedżerze zadań), który obniża priorytet do najniższego i kieruje proces na rdzenie energooszczędne. Program sprawdza procesy działającej gry i zdejmuje z nich ten tryb udokumentowaną funkcją Windows, przywracając zwykły priorytet. Niczego nie zmienia na stałe.

Czwarta strona zakładki TUNE. Gdy działa gra (proces uruchomiony z folderu
gry wykrytej w sklepach), program włącza wybrany plan zasilania Windows, np.
Najwyższa wydajność (Ultimate Performance) z wyłączonym parkowaniem rdzeni;
po zamknięciu gry wraca na drugi wybrany plan. Plan jest zmieniany tylko przy
uruchomieniu i zamknięciu gry - ręczna zmiana planu w Windows między grami
nie jest cofana. Przy zamykaniu programu w trakcie gry wraca plan "po grze".

**Intel Power Plan i AMD Power Plan** - instalator dodaje plan zasilania na
czas gry dla procesora tego komputera (tylko gdy go nie ma; na stronie jest
też przycisk "Utwórz plan"). Intel Power Plan (w 0.66 nazywał się Tune Power
Plan; istniejący dostaje nową nazwę): kopia planu Zrównoważony z EPP 0 dla rdzeni P i E, minimalnym stanem procesora 100 %,
tylko płytkimi stanami bezczynności i bez oszczędzania energii łączy PCI
Express, USB i dysków. W Tune Mark samo EPP 0 dało czas klatki równiejszy
o 12 % i opóźnienie niższe o 7,5 %. Bez wybranego planu gry strona podpowiada
ten plan.

AMD Power Plan: te same ustawienia łączy, USB, dysków i uśpienia oraz EPP 0
i agresywny tryb zwiększania wydajności, ale parkowanie rdzeni, stany
bezczynności i minimalny stan procesora wracają do wartości domyślnych
Windows (albo dostarczonych przez sterownik chipsetu) - także wtedy, gdy plan
Zrównoważony ma je już zmienione. Na Ryzenach z dwoma blokami rdzeni
(zwłaszcza X3D) sterownik chipsetu AMD parkuje na czas gry drugi blok, a plan
bez parkowania to psuje; głębokie uśpienie pozostałych rdzeni jest też
potrzebne do najwyższego taktowania pojedynczych rdzeni. Plan AMD nie był
jeszcze sprawdzony na sprzęcie AMD.

**Plan zasilania karty graficznej** (strona Power plan, domyślnie wyłączone) -
program przełącza plan karty przy uruchomieniu gry, a po jej zamknięciu wraca
na wybrany plan. Na kartach NVIDIA zmienia globalne ustawienie sterownika „Tryb
zarządzania energią” (to samo, co w Panelu sterowania NVIDIA), np. „Maksymalna
wydajność” w grze i domyślne poza nią. Sterownik czyta je, gdy gra uruchamia
grafikę, dlatego program szuka nowej gry co 0,2 s. Zmierzone na RTX 5070 w Tune
Mark z limitem 30 FPS: ok. 2400 MHz bez przełączania i 2548 MHz z nim; przy
mocno obciążonej karcie nie było różnicy. Na kartach AMD Radeon przełącza gotowe
ustawienia strojenia z AMD Software (Power Saver, Quiet, Balanced, Turbo, Rage),
a przy własnym strojeniu niczego nie zmienia. Część AMD nie była sprawdzona na
sprzęcie AMD. Karty Intel Arc nie mają planów do przełączania.

**Plany Eco na czas poza grą** (strona Power plan, do wyboru jako „Plan po
zakończeniu gry”) - mniejszy pobór przy przeglądaniu i filmach, a pulpit dalej
działa płynnie. Zmierzone na i7-13850HX z RTX 5070 (1440p 280 Hz, A/B/A/B wobec
planu Zrównoważony): przy przewijaniu strony procesor 17,4 -> 10,9 W i karta
16,3 -> 8,5 W, przy YouTube 4K60 procesor 9,0 -> 8,3 W i karta 14,1 -> 9,5 W bez
dodatkowych zgubionych klatek. Koszt: przebudowa ciężkiej strony trwa 106
zamiast 76 ms, Speedometer 3 spada o 19 %, a praca pod pełnym obciążeniem trwa
o 15 % dłużej przy energii mniejszej o ok. 3 %. Z planem karty przewijanie
spadało czasem do ok. 270 z 280 FPS. W spoczynku różnicy nie było. Liczby dla
procesora w wersji 0.75.14 były wyższe, bo BIOS płyty testowej źle podawał moc
procesora (błędny IMON Offset); te zmierzono ponownie po jego poprawieniu.

- **Eco Power Plan** (procesor): Zrównoważony z limitem 3,5 GHz dla szybkich
  rdzeni i łagodniejszym podnoszeniem zegarów. Dodaje go instalator; nie był
  sprawdzony na procesorze AMD.
- **Eco (niskie zegary)** (karty NVIDIA): rdzeń do 900 MHz i niski tryb pamięci.
  Gra zdejmuje limit od razu, a inne duże obciążenie karty w kilka sekund;
  podkręcenie pamięci wraca razem z pełnymi zegarami.

**Prefetchery L2 rdzeni E wyłączone w trakcie gry** (strona Power plan,
Intel Core 12.-14. generacji z rdzeniami E Gracemont, domyślnie wyłączone):
rdzenie E same wczytują dane "na zapas" do wspólnej pamięci L3 i RAM,
konkurując z wątkami gry na rdzeniach P. Dopóki działa gra, program wyłącza
na każdym rdzeniu E MLC Streamer i L2 AMP (rejestr MSR 0x1A4, opisany przez
Intela), a po zamknięciu gry albo programu przywraca zapamiętane wartości;
co 10 s sprawdza je ponownie, bo uśpienie przywraca wartości fabryczne. Na
i7-13850HX w Tune Mark: 1% low +4 %, średnie FPS +2 %, czas klatki
równiejszy o 13 %, opóźnienie -11 %. Programy obciążające rdzenie E
(kompilacja, kodowanie wideo) działają w trakcie gry wolniej. Wymaga PawnIO
i uprawnień administratora.

## BENCH - test wydajności procesora i karty graficznej

- **Wydajność procesora** (w stylu CPU-Z): po 10 s na jednym wątku (rdzenie
  P - Windows wybiera najszybszy) i na wszystkich wątkach. Skala jest własna,
  wyniki nie są porównywalne z CPU-Z - służą do porównań na tym samym
  komputerze, np. przed i po undervoltingu. Obok wyniku: najwyższa
  temperatura i moc procesora w trakcie testu (wymagają odczytu przez PawnIO,
  administrator).
- **GPU Benchmark (Tune Mark)**: test karty graficznej to osobny program
  w Unreal Engine 5 ([TuneMark](https://github.com/Atimaniac/tunemark)) i nie
  jest dołączony do Tune Center. Przycisk "Pobierz test GPU" pobiera jego
  najnowsze wydanie (około 8 GB w kilku częściach; na czas instalacji
  potrzeba około 16 GB wolnego miejsca) tylko przez HTTPS i tylko z tego
  repozytorium, sprawdza sumę SHA-256 każdej części i całego archiwum, i
  rozpakowuje je do `%LOCALAPPDATA%\TuneCenter\TuneMark`. Przerwane
  pobieranie wznawia się od części już pobranych. Potem przycisk zmienia się
  w "Uruchom test GPU". Test działa we własnym oknie i oddaje wynik (Score),
  średnie FPS i tryb oświetlenia, a Tune Center w tym czasie zapisuje
  najwyższą temperaturę i średni pobór mocy karty. Tryb (RT - sprzętowy ray
  tracing, albo oświetlenie programowe) jest pokazany obok wyniku, a historia
  zaznacza najlepszy wynik osobno dla każdego trybu, bo wyników z RT i bez
  nie wolno porównywać. Zamknięcie okna testu przed końcem nie zapisuje
  wyniku.
- **Historia**: procesor i karta mają osobne listy 10 ostatnich wyników,
  każdą czyści się osobno.

OPTIONS i ABOUT otwierają się przyciskami w prawym dolnym rogu, obok
UPDATE.

- **Przebieg rozgrzewkowy**: po zmianie wersji testu, sterownika karty albo Windows shadery kompilują się od nowa i zaniżają wynik, zwłaszcza 1% low. Program uruchamia wtedy Tune Mark dwa razy i liczy dopiero drugi przebieg.
- **Plan zasilania w historii CPU**: przy każdym wyniku jest plan, na którym powstał, a najlepszy wynik jest zaznaczany osobno dla każdego planu. Test czeka do 4 s, aż włączy się plan na czas gry.
- **Aktualizacja Tune Mark**: gdy test jest zainstalowany, zakładka BENCH raz na uruchomienie sprawdza jego najnowsze wydanie i pokazuje przycisk „Aktualizuj Tune Mark do ...”, gdy jest nowsze; pobranie zastępuje zainstalowany test, a zapisane wyniki zostają. Tune Mark 1.3 dodaje NVIDIA Reflex i NVIDIA DLSS na życzenie (`-TCBenchReflex`, `-TCBenchDLSS`); przebieg domyślny się nie zmienił, więc wcześniejsze wyniki pozostają porównywalne.

## Minimalizowanie do zasobnika

Domyślnie przycisk minimalizacji chowa okno do zasobnika systemowego (ikona
przy zegarze) zamiast na pasek zadań. Lewy klik na ikonie przywraca okno,
prawy otwiera menu "Pokaż Tune Center" / "Zakończ". Sterowanie wentylatorami
i licznik energii działają dalej. Pole "Minimalizuj do zasobnika" w zakładce OPTIONS
wyłącza to zachowanie. Autostart uruchamia program od razu w zasobniku.

Program działa w jednej kopii: ponowne uruchomienie pokazuje okno już
działającego programu (także schowane w zasobniku). Jeśli powłoka Windows nie
ma obszaru powiadomień (np. zastępcza powłoka zamiast Eksploratora - brak okna
`Shell_TrayWnd`), okno nie jest chowane, tylko zwyczajnie minimalizowane na
pasek zadań; OPTIONS pokazuje wtedy notatkę.

Czujniki są odczytywane co sekundę w osobnym wątku programu (bez procesu w
tle). Przy zamykaniu programu, a także przy jego awarii, wentylatory płyty
wracają pod sterowanie BIOS-u.

Okno schowane w zasobniku nie jest rysowane i praktycznie nie obciąża
procesora (wcześniejsze wersje z eframe 0.29 zajmowały wtedy cały rdzeń).
Animacja wentylatorów w zakładce FAN jest ograniczona do 20 klatek/s.

Windows może schować nową ikonę pod strzałką "^" przy zegarze; można ją
stamtąd przeciągnąć na pasek.

## Zmiana rozmiaru okna

Układ dopasowuje się do okna: zakładki, przyciski i pola w nagłówku
zawijają się do kolejnych wierszy, kafelki w "Power" i "Czujniki" układają
się w tylu kolumnach, ile się mieści, a dłuższe listy można przewijać.
Najmniejszy rozmiar okna to 420 x 420.

## Język

Program ma dwa języki: polski i angielski. Przełącza się je w zakładce OPTIONS
("Język / Language"); zmiana działa od razu, tylko menu ikony w zasobniku
zmienia język po ponownym uruchomieniu. Nazwy zakładek są takie same w obu
językach.

Instalator pyta o język na początku. Wybór trafia do pliku
`default-language.txt` obok programu i jest językiem domyślnym, dopóki nie
zmienisz go w OPTIONS (własny wybór jest zapisany w ustawieniach i ma
pierwszeństwo, także po aktualizacji).

## Czcionka

Cały interfejs jest pisany czcionką Inter wbudowaną w program: zwykłą w treści,
półgrubą na zakładkach i przyciskach paska stanu, pogrubioną kursywą w napisie
"TUNE CENTER".

## Aktualizacja sterownika NVIDIA

Program sprawdza na serwerze NVIDIA najnowszy sterownik Game Ready (WHQL)
dla Twojej karty - 30 s po starcie i potem co 6 godzin (OPTIONS: "Sprawdzaj
aktualizacje sterownika NVIDIA", "Sprawdź teraz"). Gdy jest nowszy niż
zainstalowany, na dole okna pojawia się "Nowy sterownik NVIDIA X" i przycisk
"Zainstaluj X": program pobiera paczkę z download.nvidia.com, rozpakowuje
tylko sterownik grafiki, audio HDMI i PhysX (bez NVIDIA App i telemetrii) i
instaluje je w trybie cichym, bez restartu. Ekran mignie kilka razy - zamknij
wcześniej gry.

## Aktualizacje

Przycisk UPDATE (sprawdzenie aktualizacji) jest w prawym dolnym rogu okna. Program pyta
GitHub o najnowsze wydanie repozytorium `Atimaniac/tune-center` i porównuje
jego znacznik z własną wersją. Gdy jest nowsza, w tym samym miejscu pojawia
się przycisk "Zainstaluj X" i odnośnik "co nowego" do strony wydania.

"Zainstaluj X":

- pobiera załącznik `*Setup.exe` wydania do katalogu tymczasowego Windows
  (`TuneCenter-Setup-update.exe`),
- sprawdza, że to plik .exe, uruchamia go w trybie cichym
  (`/SILENT /SUPPRESSMSGBOXES /NORESTART /LANG=pl|en`, język jak w programie)
  i zamyka program zwykłą drogą - wentylatory i karta wracają do automatu,
- instalator podmienia pliki, zostawia ustawienia i profile, a na końcu
  uruchamia program ponownie.

Pobierane są tylko pliki spod adresu
`https://github.com/Atimaniac/tune-center/releases/download/...` (także
przekierowania tylko po HTTPS). Gdy wydanie nie ma takiego instalatora,
zamiast przycisku jest odnośnik "Dostępna wersja X - pobierz" do strony
wydania. Gdy pobieranie się nie uda, pojawia się błąd i odnośnik
"pobierz ręcznie".

Sprawdzanie odbywa się też przy każdym starcie (można to wyłączyć w OPTIONS);
wtedy informacja pojawia się tylko wtedy, gdy jest nowsza wersja.

Żeby to działało, wydania trzeba publikować na GitHubie:

1. Podnieś wersję w `Cargo.toml` i `installer.iss`, zbuduj instalator.
2. Na stronie repozytorium: Releases > Draft a new release.
3. Znacznik (tag) w postaci `v0.17.0` - taki sam numer jak w `Cargo.toml`.
4. Dołącz `TuneCenter-Setup.exe` (nazwa musi kończyć się na `Setup.exe`)
   i opublikuj (nie jako pre-release).

Instalator można też uruchomić cicho samodzielnie:
`TuneCenter-Setup.exe /SILENT /SUPPRESSMSGBOXES /LANG=pl`. Pytania dostają
wtedy domyślne odpowiedzi: aktualizacja i naprawa przechodzą, zastąpienie
nowszej wersji starszą jest odrzucane.

Repozytorium musi być publiczne. Zapytanie wykonuje `curl.exe` dołączony do
Windows 10 i 11. Nazwę repozytorium ustawia stała `REPO` w `src/update.rs`.

## Motyw

Lista "Motyw" w zakładce OPTIONS: **Tune** (granat z niebieską poświatą),
**Neon Green** (czerń i zieleń, ukośne smugi światła), **Neon City** (fiolet,
cyjan i magenta, miasto nocą i postać w nagłówku, ulica z odbiciami neonów na
dole okna) i **Crimson** (czerń i czerwień). Pole "Jasny motyw" (białe tło,
czarny tekst) działa tylko w motywie Tune. Układ i działanie programu są we
wszystkich motywach takie same. Wybór jest zapamiętywany.

## Ikona i nazwa

- Ikona programu jest w `assets\` (`icon.ico` dla pliku .exe i instalatora,
  `icon-128.rgba` dla okna, `icon.png` do podglądu).
- Po zmianie nazwy z PCTune program sam przejmuje stare ustawienia
  (`pctune-config.json`) i stare zadanie autostartu.

## Skąd pochodzą odczyty

| Odczyt | Źródło | Sterownik PawnIO |
| --- | --- | --- |
| Karta Nvidia: temperatura, zegary, napięcie, użycie | NVAPI (sterownik Nvidii) | nie |
| Karta Nvidia: pobór mocy, temperatura pamięci, wentylatory | NVML (sterownik Nvidii) | nie |
| Karta Nvidia RTX 50: hotspot; RTX 30/40/50: temperatura pamięci, gdy NVML jej nie podaje | rejestry karty, tylko odczyt (moduł PawnIO Nvidia) | tak |
| Karta AMD: temperatura, hotspot, wentylator, moc, zegary | ADLX (sterownik AMD) | nie |
| Temperatura karty w SENSORS | wprost ze sterownika karty | nie |
| Moc karty w POWER | wprost ze sterownika karty; czujniki są zapasem | nie |
| Wentylatory karty w FAN (odczyt i sterowanie) | wprost ze sterownika karty (NVML / ADLX) | nie |
| Dyski | API dysków Windows | nie |
| Bateria laptopa | API baterii Windows | nie |
| Temperatura płyty, gdy jej układu nie da się odczytać | strefy termiczne ACPI (licznik wydajności Windows) | nie |
| Temperatura i moc procesora | własny kod programu (moduły PawnIO IntelMSR / AMDFamily17) | tak |
| Temperatury pamięci RAM | własny kod programu (moduły PawnIO SmbusI801 / SmbusPIIX4) | tak |
| Wentylatory i temperatury płyty głównej | własny kod programu (moduł PawnIO LpcIO) | tak |
| Zakładka CPU (strojenie) | moduły PawnIO | tak |
| Podświetlenie RAM (zakładka RGB) | moduł PawnIO SmbusI801 | tak |

PawnIO jest opcjonalny: instalator pozwala go odznaczyć, a program bez niego
pokazuje wszystko z górnej części tabeli. Licznik energii w POWER działa wtedy
z samej karty graficznej. Gdy okno jest schowane w zasobniku, interfejs nie
jest rysowany, ale odczyty są dalej odświeżane co sekundę. Jeśli odczyt ze sterownika jest starszy niż 3 s, licznik
przechodzi na czujniki.

### Wentylatory karty graficznej przez sterownik

Program steruje wentylatorami karty sam, w osobnym wątku (działa też przy
oknie schowanym w zasobniku): Nvidia przez NVML, AMD przez ADLX (krzywa
wentylatora). Wszystkie wentylatory jednej karty dostają to samo
wysterowanie i są w zakładce FAN jedną kartą "GPU Fan".

Zabezpieczenia:

- wentylator w trybie Auto nie jest dotykany - steruje nim karta,
- gdy karta osiągnie 88 °C, program oddaje wentylator automatowi karty,
  niezależnie od ustawień,
- krzywa bez odczytu temperatury też oddaje sterowanie karcie,
- przy zamykaniu programu karta wraca do automatu.

Jeśli program zostanie zabity (np. z Menedżera zadań) w trakcie sterowania
ręcznego, wentylator zostaje na ostatnim wysterowaniu do ponownego
uruchomienia programu albo restartu komputera.

Gdy sterownik karty nie udostępnia sterowania, wentylatorem karty steruje
sama karta. Ustawienia zapisane przez starsze wersje (sterowanie przez proces
czujników) są przenoszone na sterowanie przez sterownik.

### Temperatury dysków

Zakładka SENSORS czyta temperatury dysków wprost z Windows
(`IOCTL_STORAGE_QUERY_PROPERTY`), co 10 sekund. Tą drogą temperaturę podają
przede wszystkim dyski NVMe i część dysków SATA; dysku, którego Windows nie
podaje, program nie pokazuje.

Starsze programy do czujników używały sterownika WinRing0. Nie korzystamy z
niego: Windows Defender blokuje go jako podatny na ataki.

Odczyty karty graficznej działają także wtedy, gdy PawnIO nie jest
zainstalowany.

Temperatury procesora i wentylatorów płyty głównej nie da się odczytać bez
sterownika jądra. Intel i AMD nie udostępniają do tego API dla zwykłych
programów: temperatura procesora jest w rejestrach MSR, a wentylatorami
steruje układ Super I/O na płycie - do obu Windows dopuszcza tylko sterownik.
PawnIO jest takim sterownikiem (podpisanym); alternatywą byłby inny sterownik
tego samego rodzaju, a nie jego brak.

## Informacje o karcie: hotspot, HAGS, Resizable BAR

W zakładce NVIDIA > Overclock > Informacje:

- **Temperatura hotspot** - najcieplejszy punkt karty. Karty AMD podają go w
  sterowniku (ADLX). Karty GeForce RTX serii 50 nie udostępniają go w API
  sterownika (sprawdzone pod obciążeniem na RTX 5070: wszystkie czujniki NVAPI
  i NVML to rdzeń albo pamięć), więc program czyta go z rejestrów karty przez
  sterownik PawnIO i oficjalny moduł Nvidia z PawnIO.Modules (tylko odczyt;
  na RTX 5070 hotspot jest kilka stopni cieplejszy od rdzenia). Ten sam moduł
  podaje temperaturę najcieplejszego układu pamięci, gdy NVML jej nie podaje
  (RTX 50). Bez PawnIO wiersz Hot Spot pokazuje "niedostępny". Hotspot można
  też włączyć w OSD (HS). "Temperatura
  GPU" na RTX 50 ma dokładność do części stopnia.
- **HAGS** (sprzętowo przyspieszane planowanie GPU) - stan ustawienia Windows
  i przycisk Włącz/Wyłącz. Program zmienia tę samą wartość co przełącznik w
  Ustawieniach Windows (`HwSchMode` w rejestrze). Zmiana działa po restarcie
  komputera.
- **Resizable BAR** - tylko odczyt. Program sprawdza rozmiar okna pamięci
  przydzielonego karcie: 256 MB oznacza wyłączony, większe okno - włączony.
  Rozmiar pochodzi z zasobów przydzielonych karcie przez Windows (CfgMgr32,
  jak karta "Zasoby" w Menedżerze urządzeń, z dużymi oknami 64-bitowymi),
  odczytywanych raz przy starcie, w tle; gdy się nie uda, w wierszu jest
  "nieznane".
  Resizable BAR włącza się w BIOS-ie płyty głównej.
- **Firmware GSP (eksperymentalne)** - tylko karty NVIDIA. GSP to procesor
  pomocniczy kart od serii RTX 20; z firmware GSP część pracy sterownika
  przechodzi z procesora komputera na kartę. Wiersz pokazuje stan podany
  przez sterownik (oficjalne NVML): aktywne z wersją firmware albo
  nieaktywne. W Windows NVIDIA nie włącza go domyślnie i tego nie wspiera.
  - "Włącz..." pokazuje ostrzeżenie, a po potwierdzeniu zapisuje wartość
    `EnableGpuFirmware` = 1 w kluczu sterownika karty (nazwa opcji z
    publicznego kodu sterownika NVIDII). Działa po restarcie komputera.
  - U części osób skraca to opóźnienia DPC sterownika, u innych pogarsza
    1% low. Zmierz przed i po: TUNE > Stutter i TUNE > FPS.
  - Zabezpieczenie: razem z wpisem powstaje zadanie Harmonogramu
    `TuneCenterGspGuard`, uruchamiane przy starcie systemu. Po restarcie masz
    10 minut od startu systemu, żeby kliknąć tutaj "Zostaw włączone". Bez
    potwierdzenia (np. czarny ekran) zadanie samo przywraca poprzednią
    wartość - wystarczy wtedy jeszcze raz uruchomić komputer, bez trybu
    awaryjnego. Wartość sprzed zmiany jest zapisana w `gsp.json` obok
    programu.
  - Wpis ustawiony poza programem jest pokazany i można go usunąć.
  - Ten sam przełącznik jest w TUNE > Stutter, w karcie "Eksperymentalne
    (NVIDIA)", obok pomiaru DPC.

## Diagnostyka zgodności

OPTIONS > "Diagnostyka zgodności" (albo `tunecenter.exe --diagnose` bez okna)
sprawdza, co na danym komputerze działa, a co nie - **wyłącznie odczyty**,
nic nie jest zmieniane. Raport `tunecenter-diagnostics.txt` (obok programu,
a gdy tam nie wolno pisać - w %TEMP%) zawiera dla każdego punktu OK / WARN /
FAIL i surowe dane:

- system: Windows, administrator, UAC, płyta i BIOS, moduły i sterownik
  PawnIO,
- procesor: identyfikator CPUID, surowe odczyty MSR (Intel) albo generacja,
  wersja tabeli PM i odczyty SMU (AMD), wszystko, co pokazuje zakładka CPU,
- karta: identyfikatory PCI, okna pamięci (ReBAR), brakujące funkcje NVAPI /
  NVML, ADLX, odczyty czujników, wentylator, offsety, krzywa V/F,
- czujniki (PawnIO): układ Super I/O, temperatury, wentylatory, uwagi z
  wykrywania,
- dyski, RGB (wykryte urządzenia i lista wszystkich urządzeń USB HID), TUNE,
  gry i silniki do kompilacji shaderów, raporty awarii.

Bez numerów seryjnych i adresów MAC; nazwa użytkownika i komputera są
zastępowane. "Zgłoś na GitHubie" kopiuje raport do schowka i otwiera nowe
zgłoszenie z szablonu "Compatibility report" (tytuł i podsumowanie są
wypełnione, raport wkleja się Ctrl+V). Uruchomiona z OPTIONS korzysta z
odczytów działającego programu; w trybie `--diagnose` czyta czujniki sama,
bez zmiany wentylatorów.

## Awarie

Gdy program ulegnie awarii, wentylatory płyty wracają pod sterowanie BIOS-u,
a raport (kod błędu, moduł, w którym wystąpił) trafia do pliku
`tunecenter-crash.log` obok programu; przy następnym starcie program pokazuje
go w oknie.

## Znane ograniczenia

- Zakładka POWER pokazuje tylko procesor i kartę graficzną. Dyski i płyta
  główna nie mają czujników poboru mocy, więc nie ma czego odczytać.

- Mnożniki rdzeni E (rejestr 0x650) wymagają modułu IntelMSR.bin z
  PawnIO.Modules 0.2.12 lub nowszego; starszy moduł odrzuca ten rejestr
  (błąd 0x80070005) - program pokazuje wtedy krótką informację zamiast błędu.

## Bezpieczeństwo

Wentylatory:

- Dolna granica wysterowania to 20 % (stała `MIN_PCT` w `src/config.rs`).
- Po zamknięciu programu wszystkie wentylatory wracają pod sterowanie BIOS-u.
- Gdy czujnik temperatury krzywej przestanie odpowiadać, wentylator wraca
  do trybu BIOS-u.

Karta graficzna:

- Ustawienia nie są zapisywane w karcie. Znikają po restarcie systemu lub
  sterownika, więc zawieszenie po zbyt agresywnym OC naprawia restart.
- Zmieniaj po 10-25 MHz i testuj stabilność po każdej zmianie.

Nie uruchamiaj równocześnie innych programów sterujących tym samym sprzętem
(MSI Afterburner, FanControl, oprogramowanie producenta płyty) - będą się
nadpisywać.

## Prywatność

Tune Center nie ma telemetrii, kont ani reklam. Łączy się z GitHubem
(aktualizacje programu) i z serwerami NVIDIA (aktualizacje sterownika)
wyłącznie po to, żeby sprawdzić i pobrać aktualizację; oba sprawdzania można
wyłączyć. Szczegóły: [PRIVACY.pl.md](PRIVACY.pl.md).

## Licencja

Tune Center - strojenie i monitorowanie komputera w jednym oknie\
Copyright (C) 2026 Atimaniac

Ten program jest wolnym oprogramowaniem: możesz go rozpowszechniać i
modyfikować na warunkach Powszechnej Licencji Publicznej GNU (GNU General
Public License), wydanej przez Free Software Foundation, w wersji 3 albo
(według Twojego uznania) dowolnej nowszej. Identyfikator SPDX:
`GPL-3.0-or-later`.

Program jest rozpowszechniany z nadzieją, że będzie użyteczny, ale BEZ
ŻADNEJ GWARANCJI, nawet domniemanej gwarancji PRZYDATNOŚCI HANDLOWEJ albo
PRZYDATNOŚCI DO OKREŚLONEGO CELU. Szczegóły są w Powszechnej Licencji
Publicznej GNU.

Kopia licencji jest w pliku [LICENSE](LICENSE) (wiążący jest tekst
angielski); znajdziesz ją też pod adresem <https://www.gnu.org/licenses/>.

Co to oznacza w praktyce:

- Możesz używać programu w dowolnym celu, czytać i zmieniać jego kod źródłowy
  oraz przekazywać kopie - za darmo albo odpłatnie.
- Jeśli rozpowszechniasz program albo jego zmienioną wersję, musisz robić to
  na tej samej licencji (GPL-3.0-or-later), zachować noty o prawach
  autorskich i udostępnić pełny kod źródłowy.
- Program nie ma gwarancji, a autor nie odpowiada za szkody wynikłe z jego
  używania.

Plik LICENSE jest instalowany obok programu, a nota licencyjna jest widoczna
w zakładce ABOUT. Składniki innych autorów zachowują swoje licencje - zobacz
[THIRD-PARTY.pl.md](THIRD-PARTY.pl.md).

Części Tune Center opierają się na innych otwartych projektach:

- **Kompilacja shaderów** - czytniki wielu silników gier są tłumaczeniami do
  Rust czytników z [SCSKiller](https://github.com/BlueHeisenberg/SCSKiller)
  (GPL-3.0-or-later). Tune Center jest nieoficjalnym, niezależnym programem:
  nie jest wydaniem SCSKiller i nie jest powiązany z jego autorami.
- **Czujniki płyty głównej i procesora, sterowanie wentylatorami** -
  przeniesione z
  [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor)
  (MPL-2.0).
- **Podświetlenie RGB** - tabele urządzeń, układ pakietów i parametry efektów
  z [OpenRGB](https://gitlab.com/CalcProgrammer1/OpenRGB) (GPL-2.0-or-later).

Pełna lista składników, plików i licencji jest w
[THIRD-PARTY.pl.md](THIRD-PARTY.pl.md).

## Stan projektu

- Projekt nie był kompilowany w całości ani uruchamiany na prawdziwym
  sprzęcie; możliwe drobne błędy kompilacji do poprawienia. Sprawdzona jest
  składnia wszystkich plików Rust i obliczanie krzywej wentylatorów.
- Obsługa kart AMD (`src/gpu/amd.rs`) opiera się na oficjalnym ADLX SDK
  (układy interfejsów z nagłówków C i kolejność wywołań z przykładów GPUTuning).
  Kod jest sprawdzony kompilatorem, ale nie był
  uruchomiony na karcie Radeon.
- Funkcje krzywej V/F i zapisu offsetów są nieudokumentowane przez Nvidię.
  Jeśli sterownik odrzuci strukturę, program pokaże błąd w pasku stanu
  (np. "niezgodna wersja struktury") i niczego nie zapisze.
- W BIOS-ie złącza wentylatorów powinny być w trybie PWM lub DC zgodnym
  z podłączonym wentylatorem; inaczej zmiana wysterowania nic nie da.
- Nazwy typu "Fan #2" pochodzą z układu Super I/O. Które złącze jest które,
  najłatwiej sprawdzić, ustawiając po kolei 100 % w trybie ręcznym.
