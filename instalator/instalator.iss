; Instalator SzyfroWizera (Inno Setup 6), dla bieżącego użytkownika, bez administratora.
; ISCC /DWersja=1.01 /DProgram=<folder z SzyfroWizer.exe> /DWynik=<folder na instalator> instalator.iss
; Skojarzenia i menu robi szw.exe: ten sam kod co „Ustawienia programu”, z pamięcią poprzednich programów.
#ifndef Wersja
  #error Podaj /DWersja=
#endif
#ifndef Program
  #define Program "..\target\release"
#endif
#ifndef Wynik
  #define Wynik "."
#endif
#define Exe "SzyfroWizer.exe"

[Setup]
AppId={{B7C0E5D4-3A7E-4B0D-9F55-6B1D0C7A2E18}
AppName=SzyfroWizer
AppVersion={#Wersja}
AppVerName=SzyfroWizer {#Wersja}
AppPublisher=SzyfroWizer
#ifdef Adres
AppSupportURL={#Adres}
AppUpdatesURL={#Adres}
#endif
VersionInfoVersion={#Wersja}.0.0
VersionInfoDescription=SzyfroWizer, instalator
DefaultDirName={localappdata}\Programs\SzyfroWizer
DisableDirPage=no
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir={#Wynik}
OutputBaseFilename=SzyfroWizer_{#Wersja}_instalator
SetupIconFile=..\okno\src-tauri\icons\icon.ico
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ShowLanguageDialog=no
LanguageDetectionMethod=none
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
CloseApplications=yes
RestartApplications=no
UninstallDisplayIcon={app}\{#Exe}
UninstallDisplayName=SzyfroWizer {#Wersja}

[Languages]
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"

[Tasks]
Name: "pulpit"; Description: "Skrót na pulpicie"; GroupDescription: "Skróty:"
Name: "roz_szw"; Description: "SZW, archiwa SzyfroWizera"; GroupDescription: "Otwieraj podwójnym kliknięciem w SzyfroWizerze:"
Name: "roz_zip"; Description: "ZIP"; GroupDescription: "Otwieraj podwójnym kliknięciem w SzyfroWizerze:"; Flags: unchecked
Name: "roz_7z"; Description: "7z"; GroupDescription: "Otwieraj podwójnym kliknięciem w SzyfroWizerze:"; Flags: unchecked
Name: "roz_rar"; Description: "RAR"; GroupDescription: "Otwieraj podwójnym kliknięciem w SzyfroWizerze:"; Flags: unchecked
Name: "roz_tar"; Description: "TAR, GZ, TGZ, XZ, TXZ, ZST, BZ2"; GroupDescription: "Otwieraj podwójnym kliknięciem w SzyfroWizerze:"; Flags: unchecked
Name: "menu"; Description: "Dodaj polecenia SzyfroWizera do menu prawego przycisku"; GroupDescription: "Eksplorator plików:"

[Dirs]
; folder „dane” obok programu trzyma pamięć podręczną okna
Name: "{app}\dane"

[Files]
Source: "{#Program}\SzyfroWizer.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Program}\szw.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Program}\WebView2Loader.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Program}\LICENCJA_UnRAR.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Program}\LICENCJE_BIBLIOTEK.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\SzyfroWizer"; Filename: "{app}\{#Exe}"; Check: ZeSkrotami
Name: "{autodesktop}\SzyfroWizer"; Filename: "{app}\{#Exe}"; Tasks: pulpit

[Run]
Filename: "{app}\szw.exe"; Parameters: "skojarz ""{app}\{#Exe}""{code:Rozszerzenia}"; Flags: runhidden; StatusMsg: "Kojarzę pliki z programem..."; Check: ZmienSkojarzenia
Filename: "{app}\szw.exe"; Parameters: "menu-wlacz ""{app}\{#Exe}"""; Flags: runhidden; Tasks: menu
Filename: "{app}\szw.exe"; Parameters: "menu-wylacz ""{app}\{#Exe}"""; Flags: runhidden; Tasks: not menu; Check: MenuJestNasze
; Windows sam nie pozwala programom zmieniać wybranych już aplikacji domyślnych
Filename: "ms-settings:defaultapps?registeredAppUser=SzyfroWizer"; Description: "Potwierdź programy domyślne w Ustawieniach Windows"; Flags: shellexec nowait postinstall skipifsilent unchecked; Check: SaRozszerzenia
Filename: "{app}\{#Exe}"; Description: "Uruchom SzyfroWizer"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\szw.exe"; Parameters: "odinstaluj ""{app}\{#Exe}"""; Flags: runhidden; RunOnceId: "Wpisy"

[UninstallDelete]
; klucze z %APPDATA%\SzyfroWizer celowo zostają: bez nich archiwów nikt nie otworzy
Type: filesandordirs; Name: "{app}\dane"
Type: files; Name: "{app}\harmonogram.json"
Type: files; Name: "{app}\harmonogram_*.lock"
Type: files; Name: "{app}\szw_pomiary.json"
Type: dirifempty; Name: "{app}"

[Code]
var
  TasksUstawione: Boolean;

function ZeSkrotami: Boolean;
begin
  Result := not WizardNoIcons;
end;

function Rozszerzenia(Param: String): String;
begin
  Result := '';
  if WizardIsTaskSelected('roz_szw') then Result := Result + ' szw';
  if WizardIsTaskSelected('roz_zip') then Result := Result + ' zip';
  if WizardIsTaskSelected('roz_7z') then Result := Result + ' 7z';
  if WizardIsTaskSelected('roz_rar') then Result := Result + ' rar';
  if WizardIsTaskSelected('roz_tar') then Result := Result + ' tar gz tgz xz txz zst bz2';
end;

function SaRozszerzenia: Boolean;
begin
  Result := Rozszerzenia('') <> '';
end;

function PolecenieNasze(Klucz: String): Boolean;
var
  T: String;
begin
  Result := RegQueryStringValue(HKCU, 'Software\Classes\' + Klucz, '', T) and
    (Pos(Lowercase('"' + ExpandConstant('{app}\{#Exe}') + '"'), Lowercase(T)) = 1);
end;

function Kojarzy(R: String): Boolean;
var
  T: String;
begin
  Result := RegQueryStringValue(HKCU, 'Software\Classes\.' + R, '', T) and
    (CompareText(T, 'SzyfroWizer.' + R) = 0) and PolecenieNasze('SzyfroWizer.' + R + '\shell\open\command');
end;

function MenuJestNasze: Boolean;
begin
  Result := PolecenieNasze('*\shell\SzyfroWizer\shell\1spakuj\command');
end;

{ Bez zaznaczonych rozszerzeń ruszamy tylko własne, wcześniejsze skojarzenia, nie te z kopii przenośnej. }
function ZmienSkojarzenia: Boolean;
begin
  Result := SaRozszerzenia or Kojarzy('szw') or Kojarzy('zip') or Kojarzy('7z') or Kojarzy('rar') or Kojarzy('tar') or
    Kojarzy('gz') or Kojarzy('tgz') or Kojarzy('xz') or Kojarzy('txz') or Kojarzy('zst') or Kojarzy('bz2');
end;

procedure Ustaw(Zadanie: String; Tak: Boolean);
begin
  if Tak then WizardSelectTasks(Zadanie) else WizardSelectTasks('!' + Zadanie);
end;

{ Aktualizacja pokazuje stan z Windows, bo skojarzenia można zmienić też w samym programie. }
procedure CurPageChanged(Strona: Integer);
begin
  if (Strona = wpSelectTasks) and not TasksUstawione and FileExists(ExpandConstant('{app}\{#Exe}')) and
     RegKeyExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{B7C0E5D4-3A7E-4B0D-9F55-6B1D0C7A2E18}_is1') then
  begin
    Ustaw('roz_szw', Kojarzy('szw'));
    Ustaw('roz_zip', Kojarzy('zip'));
    Ustaw('roz_7z', Kojarzy('7z'));
    Ustaw('roz_rar', Kojarzy('rar'));
    Ustaw('roz_tar', Kojarzy('tar'));
    Ustaw('menu', MenuJestNasze);
  end;
  if Strona = wpSelectTasks then TasksUstawione := True;
end;

function JestWebView2: Boolean;
var
  T, K: String;
begin
  K := 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  Result := (RegQueryStringValue(HKLM32, 'SOFTWARE\' + K, 'pv', T) or RegQueryStringValue(HKCU, 'Software\' + K, 'pv', T)) and
    (T <> '') and (T <> '0.0.0.0');
end;

function InitializeSetup: Boolean;
begin
  Result := True;
  if not JestWebView2 then
    SuppressibleMsgBox('Okno SzyfroWizera potrzebuje składnika Microsoft Edge WebView2, którego tu nie widać.' + #13#10 +
      'Instalacja będzie kontynuowana. Jeśli program się nie otworzy, pobierz WebView2 ze strony Microsoftu.', mbInformation, MB_OK, IDOK);
end;

function InitializeUninstall: Boolean;
begin
  Result := True;
  while Result and CheckForMutexes('pl.szyfrowizer.okno-sim') do
    Result := SuppressibleMsgBox('SzyfroWizer jest uruchomiony. Zamknij go i wybierz „Ponów próbę”.', mbError, MB_RETRYCANCEL, IDCANCEL) = IDRETRY;
end;

procedure CurUninstallStepChanged(Krok: TUninstallStep);
var
  P: String;
begin
  P := ExpandConstant('{userappdata}\SzyfroWizer\klucze_komputera.json');
  if (Krok = usPostUninstall) and FileExists(P) then
    SuppressibleMsgBox('Klucz tego komputera został na dysku, bo otwiera archiwa zaszyfrowane bez hasła:' + #13#10 + P + #13#10#13#10 +
      'Usuń go tylko wtedy, gdy nie masz już takich archiwów.', mbInformation, MB_OK, IDOK);
end;
