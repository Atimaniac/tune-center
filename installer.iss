; Instalator Tune Center (Inno Setup 6.3 lub nowszy).
; Budowanie: .\build-installer.ps1  ->  installer-output\TuneCenter-Setup.exe
;
; Instalator kopiuje zawartosc dist\ i - za zgoda uzytkownika - instaluje
; brakujacy sterownik PawnIO przez winget. Od 0.42.0 program czyta czujniki
; sam (bez procesu na .NET), wiec .NET nie jest potrzebny.
;
; Gdy program jest juz zainstalowany, instalator dziala jako aktualizacja:
; informuje o wersjach, zamyka dzialajacy program, podmienia pliki w tym samym
; katalogu i zostawia ustawienia. AppGuid musi pozostac ten sam we wszystkich
; wersjach, a AppVersion trzeba podnosic razem z wersja w Cargo.toml.
;
; Instalator jest dwujezyczny (polski i angielski). Wybrany jezyk trafia do
; pliku default-language.txt obok programu i jest domyslnym jezykiem programu,
; dopoki uzytkownik nie zmieni go w zakladce OPTIONS.
;
; Tryb cichy (aktualizacja z programu): /SILENT /SUPPRESSMSGBOXES /NORESTART /LANG=pl|en
; Pytania maja wtedy domyslne odpowiedzi (SuppressibleMsgBox), a po cichej
; aktualizacji program jest uruchamiany ponownie.

#define AppName "Tune Center"
#define AppVersion "0.75.51"
#define AppGuid "2F9C1B7A-4D3E-4E8B-B1C6-7A5D0E9F3C42"
#define AppExe "tunecenter.exe"

[Setup]
AppId={{{#AppGuid}}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=Atimaniac
AppPublisherURL=https://github.com/Atimaniac/tune-center
AppSupportURL=https://github.com/Atimaniac/tune-center/issues
AppUpdatesURL=https://github.com/Atimaniac/tune-center/releases
AppCopyright=Copyright (C) 2026 Atimaniac
VersionInfoCompany=Atimaniac
VersionInfoProductName={#AppName}
VersionInfoVersion={#AppVersion}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\{#AppExe}
OutputDir=installer-output
OutputBaseFilename=TuneCenter-Setup
SetupIconFile=assets\icon.ico
WizardImageFile=assets\wizard-large.bmp
WizardSmallImageFile=assets\wizard-small.bmp
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Dzialajacy program zamyka PrepareToInstall w sekcji [Code].
CloseApplications=no
UsePreviousAppDir=yes
DisableDirPage=auto
ShowLanguageDialog=yes

[Languages]
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
pl.TaskPawnIO=Zainstaluj sterownik PawnIO (opcjonalny: temperatura i moc procesora, wentylatory plyty glownej, zakladka CPU)
en.TaskPawnIO=Install the PawnIO driver (optional: CPU temperature and power, motherboard fans, CPU tab)
pl.TaskPawnIOUpdate=Zaktualizuj sterownik PawnIO (zainstalowana wersja jest starsza - nowsza obsluguje wiecej sprzetu)
en.TaskPawnIOUpdate=Update the PawnIO driver (the installed version is older - the newer one supports more hardware)
pl.GroupUpdate=Aktualizacje skladnikow (pobierane z internetu):
en.GroupUpdate=Component updates (downloaded from the internet):
pl.StatusPawnIOUpdate=Aktualizowanie sterownika PawnIO...
en.StatusPawnIOUpdate=Updating the PawnIO driver...
pl.GroupMissing=Brakujace skladniki (pobierane z internetu):
en.GroupMissing=Missing components (downloaded from the internet):
pl.TaskDesktop=Utworz skrot na pulpicie
en.TaskDesktop=Create a desktop shortcut
pl.GroupShortcuts=Skroty:
en.GroupShortcuts=Shortcuts:
pl.StatusPawnIO=Instalowanie sterownika PawnIO...
en.StatusPawnIO=Installing the PawnIO driver...
pl.RunApp=Uruchom {#AppName}
en.RunApp=Launch {#AppName}
pl.UpdateAvailable=Dostepna jest aktualizacja {#AppName}.%n%nZainstalowana wersja: %1%nNowa wersja: {#AppVersion}%n%nUstawienia i profile zostana zachowane. Zaktualizowac teraz?
en.UpdateAvailable=An update for {#AppName} is available.%n%nInstalled version: %1%nNew version: {#AppVersion}%n%nSettings and profiles will be kept. Update now?
pl.SameVersion={#AppName} {#AppVersion} jest juz zainstalowany.%n%nZainstalowac te sama wersje ponownie (naprawa plikow)?
en.SameVersion={#AppName} {#AppVersion} is already installed.%n%nInstall the same version again (repair files)?
pl.NewerInstalled=Zainstalowana jest nowsza wersja {#AppName} (%1).%n%nTen instalator zawiera starsza wersje {#AppVersion}. Czy na pewno zastapic nia nowsza?
en.NewerInstalled=A newer version of {#AppName} (%1) is installed.%n%nThis installer contains the older version {#AppVersion}. Replace the newer one anyway?
pl.UpdateButton=Aktualizuj
en.UpdateButton=Update
pl.ReadyTitle=Gotowy do aktualizacji
en.ReadyTitle=Ready to update
pl.ReadyDescription={#AppName} %1 zostanie zaktualizowany do wersji {#AppVersion}.
en.ReadyDescription={#AppName} %1 will be updated to version {#AppVersion}.
pl.ReadyText=Kliknij Aktualizuj, aby kontynuowac. Dzialajacy program zostanie zamkniety, a ustawienia i profile pozostana bez zmian.
en.ReadyText=Click Update to continue. The running program will be closed; settings and profiles stay unchanged.
pl.UpdatingTitle=Aktualizowanie
en.UpdatingTitle=Updating
pl.UpdatingDescription=Poczekaj, az instalator zaktualizuje {#AppName} na tym komputerze.
en.UpdatingDescription=Please wait while Setup updates {#AppName} on this computer.
pl.FinishedTitle=Aktualizacja zakonczona
en.FinishedTitle=Update complete
pl.FinishedText={#AppName} zostal zaktualizowany do wersji {#AppVersion}.
en.FinishedText={#AppName} has been updated to version {#AppVersion}.
pl.MissingComponents=Nie wykryto ponizszego skladnika. Bez PawnIO program dziala, ale nie pokazuje temperatur plyty, procesora i pamieci ani mocy procesora, nie steruje wentylatorami plyty glownej i nie ma zakladki CPU. Mozna go zainstalowac recznie:
en.MissingComponents=The component below was not detected. Without PawnIO the program works, but shows no motherboard, CPU or memory temperatures or CPU power, cannot control motherboard fans and has no CPU tab. You can install it manually:

[Tasks]
Name: "pawnio"; Description: "{cm:TaskPawnIO}"; GroupDescription: "{cm:GroupMissing}"; Check: NeedsPawnIO
Name: "pawnioupdate"; Description: "{cm:TaskPawnIOUpdate}"; GroupDescription: "{cm:GroupUpdate}"; Check: OldPawnIO
Name: "desktopicon"; Description: "{cm:TaskDesktop}"; GroupDescription: "{cm:GroupShortcuts}"; Flags: unchecked

[Files]
; Wlasnych ustawien i plikow debugowania nie pakujemy do instalatora.
Source: "dist\*"; DestDir: "{app}"; Excludes: "*.pdb,*crash*.log,tunecenter-config.json,pctune-config.json,gpu-profile.json,gpu-profiles.json,gpu-settings.json,gpu-autoapply.pending,gpu-mem-scan.json,gpu-mem-scan.pending,default-language.txt,oled-fix.json,gsp.json,tunecenter-diagnostics*.txt,tunecenter-fastload.json,tunecenter-fps.json,cpu-intel.json,cpu-intel-autoapply.pending,cpu-amd.json,cpu-amd-autoapply.pending,rebar-games.json,gpu-undervolt.json,setting-tests.json"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
; Program startuje bez uprawnien administratora (od 0.17.6). Usuwa wpis
; "zawsze jako administrator" dodawany przez starsze wersje instalatora.
Root: HKLM; Subkey: "SOFTWARE\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers"; ValueType: none; ValueName: "{app}\{#AppExe}"; Flags: deletevalue uninsdeletevalue

[Run]
Filename: "{cmd}"; Parameters: "/C winget install --id namazso.PawnIO --exact --silent --accept-package-agreements --accept-source-agreements"; StatusMsg: "{cm:StatusPawnIO}"; Tasks: pawnio; Flags: waituntilterminated
Filename: "{cmd}"; Parameters: "/C winget upgrade --id namazso.PawnIO --exact --silent --accept-package-agreements --accept-source-agreements"; StatusMsg: "{cm:StatusPawnIOUpdate}"; Tasks: pawnioupdate; Flags: waituntilterminated
; Plan zasilania na czas gry: Intel Power Plan albo AMD Power Plan (tworzony tylko, gdy go nie ma).
Filename: "{app}\{#AppExe}"; Parameters: "--install-power-plan"; Flags: runhidden waituntilterminated
Filename: "{app}\{#AppExe}"; Description: "{cm:RunApp}"; Flags: nowait postinstall skipifsilent
; Po cichej aktualizacji (przycisk "Zainstaluj" w programie) program wraca sam.
Filename: "{app}\{#AppExe}"; Flags: nowait; Check: SilentUpgrade

[InstallDelete]
; Pozostalosc po procesie czujnikow na .NET 8 (w .NET 11 ta biblioteka jest wbudowana).
Type: files; Name: "{app}\System.Threading.AccessControl.dll"
; Dawny proces czujnikow (.NET, LibreHardwareMonitor) - od 0.42.0 niepotrzebny.
Type: files; Name: "{app}\sensor-bridge.*"
Type: files; Name: "{app}\LibreHardwareMonitorLib.dll"
Type: files; Name: "{app}\BlackSharp.Core.dll"
Type: files; Name: "{app}\DiskInfoToolkit.dll"
Type: files; Name: "{app}\HidSharp.dll"
Type: files; Name: "{app}\Mono.Posix.NETStandard.dll"
Type: files; Name: "{app}\MonoPosixHelper.dll"
Type: files; Name: "{app}\libMonoPosixHelper.dll"
Type: files; Name: "{app}\RAMSPDToolkit-NDD.dll"
Type: files; Name: "{app}\System.CodeDom.dll"
Type: files; Name: "{app}\System.IO.Ports.dll"
Type: files; Name: "{app}\System.Management.dll"
Type: filesandordirs; Name: "{app}\de-DE"
Type: filesandordirs; Name: "{app}\es-ES"

[UninstallRun]
; Usuwa zadanie autostartu utworzone przez opcje "Uruchamiaj z systemem".
Filename: "schtasks"; Parameters: "/Delete /TN TuneCenter /F"; Flags: runhidden; RunOnceId: "RemoveAutostart"
; Firmware GSP wlaczone przez program: przywraca poprzednia wartosc w
; rejestrze i usuwa zadanie zabezpieczajace.
Filename: "{app}\{#AppExe}"; Parameters: "--gsp-uninstall"; Flags: runhidden; RunOnceId: "RestoreGsp"
Filename: "schtasks"; Parameters: "/Delete /TN TuneCenterGspGuard /F"; Flags: runhidden; RunOnceId: "RemoveGspGuard"

[UninstallDelete]
Type: files; Name: "{app}\tunecenter-config.json"
Type: files; Name: "{app}\gsp.json"
Type: files; Name: "{app}\gpu-profile.json"
Type: files; Name: "{app}\gpu-profiles.json"
Type: files; Name: "{app}\gpu-settings.json"
Type: files; Name: "{app}\gpu-mem-scan.json"
Type: files; Name: "{app}\gpu-mem-scan.pending"
Type: files; Name: "{app}\gpu-autoapply.pending"
Type: files; Name: "{app}\cpu-intel.json"
Type: files; Name: "{app}\cpu-intel-autoapply.pending"
Type: files; Name: "{app}\cpu-amd.json"
Type: files; Name: "{app}\cpu-amd-autoapply.pending"
Type: files; Name: "{app}\rebar-games.json"
Type: files; Name: "{app}\gpu-undervolt.json"
Type: files; Name: "{app}\setting-tests.json"
Type: files; Name: "{app}\default-language.txt"

[Code]
const
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{{#AppGuid}}_is1';

var
  { Wersja juz zainstalowanego programu; pusta przy pierwszej instalacji. }
  InstalledVersion: String;

function IsUpgrade: Boolean;
begin
  Result := InstalledVersion <> '';
end;

{ Cicha aktualizacja istniejacej instalacji - wtedy program jest uruchamiany ponownie. }
function SilentUpgrade: Boolean;
begin
  Result := WizardSilent and IsUpgrade;
end;

function ReadInstalledVersion: String;
begin
  Result := '';
  if not RegQueryStringValue(HKLM, UninstallKey, 'DisplayVersion', Result) then
    RegQueryStringValue(HKCU, UninstallKey, 'DisplayVersion', Result);
end;

{ Zwraca -1, 0 albo 1: zainstalowana wersja starsza, taka sama, nowsza od tej z instalatora. }
function CompareWithInstalled: Integer;
var
  Installed, This: Int64;
begin
  if StrToVersion(InstalledVersion, Installed) and StrToVersion('{#AppVersion}', This) then
    Result := ComparePackedVersion(Installed, This)
  else
    Result := CompareText(InstalledVersion, '{#AppVersion}');
end;

function InitializeSetup: Boolean;
var
  Order: Integer;
begin
  Result := True;
  InstalledVersion := ReadInstalledVersion;
  if not IsUpgrade then
    Exit;

  { Przy /SUPPRESSMSGBOXES obowiazuje ostatni argument: aktualizacja i naprawa
    przechodza, a zastapienie nowszej wersji starsza jest odrzucane. }
  Order := CompareWithInstalled;
  if Order < 0 then
    Result := SuppressibleMsgBox(FmtMessage(CustomMessage('UpdateAvailable'), [InstalledVersion]),
      mbConfirmation, MB_YESNO, IDYES) = IDYES
  else if Order = 0 then
    Result := SuppressibleMsgBox(CustomMessage('SameVersion'),
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDYES) = IDYES
  else
    Result := SuppressibleMsgBox(FmtMessage(CustomMessage('NewerInstalled'), [InstalledVersion]),
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES;
end;

{ Przy aktualizacji kreator mowi o aktualizowaniu, a nie o instalowaniu. }
procedure CurPageChanged(CurPageID: Integer);
begin
  if not IsUpgrade then
    Exit;

  if CurPageID = wpReady then
  begin
    WizardForm.NextButton.Caption := CustomMessage('UpdateButton');
    WizardForm.PageNameLabel.Caption := CustomMessage('ReadyTitle');
    WizardForm.PageDescriptionLabel.Caption :=
      FmtMessage(CustomMessage('ReadyDescription'), [InstalledVersion]);
    WizardForm.ReadyLabel.Caption := CustomMessage('ReadyText');
  end
  else if CurPageID = wpInstalling then
  begin
    WizardForm.PageNameLabel.Caption := CustomMessage('UpdatingTitle');
    WizardForm.PageDescriptionLabel.Caption :=
      CustomMessage('UpdatingDescription');
  end
  else if CurPageID = wpFinished then
  begin
    WizardForm.FinishedHeadingLabel.Caption := CustomMessage('FinishedTitle');
    WizardForm.FinishedLabel.Caption :=
      CustomMessage('FinishedText');
  end;
end;

{ Zamyka dzialajacy program (takze schowany w zasobniku), zeby mozna bylo
  podmienic pliki. Po zamknieciu glownego programu proces czujnikow sam
  oddaje wentylatory pod sterowanie BIOS-u i konczy prace; czekamy na to,
  a dopiero potem zamykamy go na sile, gdyby wciaz dzialal. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
  TaskKill: String;
begin
  Result := '';
  TaskKill := ExpandConstant('{sys}\taskkill.exe');
  { Najpierw prosba o zamkniecie (WM_CLOSE): program oddaje wentylatory karty
    automatowi. Przy aktualizacji z programu jest juz zwykle zamkniety. }
  Exec(TaskKill, '/IM {#AppExe}', '', SW_HIDE, ewWaitUntilTerminated, Code);
  if Code = 0 then
    Sleep(3000);
  Exec(TaskKill, '/IM {#AppExe} /F', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Sleep(2500);
  Exec(TaskKill, '/IM sensor-bridge.exe /F', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Sleep(500);
  { Program zamkniety przez instalator to nie awaria. }
  DeleteFile(ExpandConstant('{app}\tunecenter-running.txt'));
end;

function NeedsPawnIO: Boolean;
begin
  Result := not (RegKeyExists(HKLM, 'SYSTEM\CurrentControlSet\Services\PawnIO')
    or DirExists(ExpandConstant('{commonpf64}\PawnIO')));
end;

{ Liczba z wersji "a.b.c.d" na pozycji Index (0 = pierwsza); brak = 0. }
function VersionPart(V: String; Index: Integer): Integer;
var
  I, P: Integer;
begin
  for I := 1 to Index do
  begin
    P := Pos('.', V);
    if P = 0 then
    begin
      Result := 0;
      Exit;
    end;
    Delete(V, 1, P);
  end;
  P := Pos('.', V);
  if P > 0 then
    V := Copy(V, 1, P - 1);
  Result := StrToIntDef(V, 0);
end;

{ Zainstalowany PawnIO starszy niz 2.2.0 (wersja z wpisu deinstalacji). }
function OldPawnIO: Boolean;
var
  V: String;
  I, A, B: Integer;
begin
  Result := False;
  if NeedsPawnIO then
    Exit;
  if not RegQueryStringValue(HKLM, 'SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO', 'DisplayVersion', V) then
    Exit;
  for I := 0 to 2 do
  begin
    A := VersionPart(V, I);
    B := VersionPart('2.2.0', I);
    if A <> B then
    begin
      Result := A < B;
      Exit;
    end;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Missing: String;
begin
  if CurStep <> ssPostInstall then
    Exit;

  { Jezyk wybrany w instalatorze jest domyslnym jezykiem programu. }
  SaveStringToFile(ExpandConstant('{app}\default-language.txt'), ActiveLanguage, False);

  { Jesli winget nie zadzialal albo uzytkownik odznaczyl skladnik, mowimy o tym wprost. }
  Missing := '';
  if NeedsPawnIO then
    Missing := Missing + '- PawnIO: https://pawnio.eu' + #13#10;

  if Missing <> '' then
    SuppressibleMsgBox(CustomMessage('MissingComponents') + #13#10 + #13#10 + Missing,
      mbInformation, MB_OK, IDOK);
end;
