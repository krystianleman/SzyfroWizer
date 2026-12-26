; Instalator SzyfroWizera (Inno Setup 6), dla bieżącego użytkownika, bez administratora.
; ISCC /DWersja=1.05 /DProgram=<folder z SzyfroWizer.exe> /DWynik=<folder na instalator> instalator.iss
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
; /DTest: osobny wpis w Windows, żeby test nie ruszył prawdziwej instalacji
#ifdef Test
AppId=SzyfroWizerTest
#else
AppId={{B7C0E5D4-3A7E-4B0D-9F55-6B1D0C7A2E18}
#endif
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
; pierwszy w paczce: nowy silnik wypakowuje się przed instalacją, żeby zapisać zadania starego
Source: "{#Program}\szw.exe"; DestName: "szw_przekaz.exe"; Flags: dontcopy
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
Filename: "{app}\{#Exe}"; Description: "Uruchom SzyfroWizer"; Flags: nowait postinstall skipifsilent; Check: not SaZadania
; z zadaniami program startuje zawsze, także po cichej instalacji, i sam je podejmuje
Filename: "{app}\{#Exe}"; Flags: nowait; Check: SaZadania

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
  { zadania zapisane i stary program zamknięty / nowy program jest na miejscu }
  Zamkniety, Gotowe: Boolean;
  ZadaniaPrzekazane: Integer;

function SaZadania: Boolean;
begin
  Result := ZadaniaPrzekazane > 0;
end;

{ Kod wyniku jak w przekaz.rs; -1 = nie dało się uruchomić. }
function Przekaz(Co: String; var Opis: String; var Ile: Integer): Integer;
var
  P: String;
  W: TArrayOfString;
  I: Integer;
begin
  Opis := '';
  Ile := 0;
  P := ExpandConstant('{tmp}\przekaz.txt');
  DeleteFile(P);
  if not FileExists(ExpandConstant('{tmp}\szw_przekaz.exe')) then ExtractTemporaryFile('szw_przekaz.exe');
  if not Exec(ExpandConstant('{tmp}\szw_przekaz.exe'), 'przekaz ' + Co + ' "' + ExpandConstant('{app}') + '" "' + P + '"', '', SW_HIDE, ewWaitUntilTerminated, Result) then
    Result := -1;
  if LoadStringsFromFile(P, W) then
    for I := 0 to GetArrayLength(W) - 1 do
      if W[I] <> '' then begin
        Ile := Ile + 1;
        if Opis <> '' then Opis := Opis + #13#10;
        Opis := Opis + W[I];
      end;
end;

function UpdateReadyMemo(Space, NewLine, MemoUserInfoInfo, MemoDirInfo, MemoTypeInfo, MemoComponentsInfo, MemoGroupInfo, MemoTasksInfo: String): String;
var
  T: String;
  Ile: Integer;
begin
  Result := '';
  if FileExists(ExpandConstant('{app}\szw.exe')) then
    case Przekaz('lista', T, Ile) of
      10: begin
        StringChangeEx(T, #13#10, NewLine + Space, True);
        Result := 'Zadania w toku (zapiszę postęp i podejmę je po instalacji):' + NewLine + Space + T + NewLine + NewLine;
      end;
      20: Result := 'Uwaga:' + NewLine + Space + T + NewLine + NewLine;
    end;
  Result := Result + MemoDirInfo;
  if MemoTasksInfo <> '' then Result := Result + NewLine + NewLine + MemoTasksInfo;
end;

{ Niepusty wynik zatrzymuje instalację, zanim zmieni się jakikolwiek plik programu. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Strona: TOutputMarqueeProgressWizardPage;
  Opis: String;
  Ile, Kod: Integer;
begin
  Result := '';
  if not FileExists(ExpandConstant('{app}\szw.exe')) then Exit;
  Strona := CreateOutputMarqueeProgressPage('Zapisuję postęp zadań', 'SzyfroWizer zatrzymuje zadania i zapisuje je na dysku. Przy dużych plikach może to potrwać kilka minut.');
  Strona.Show;
  try
    Strona.Animate;
    Kod := Przekaz('zapisz', Opis, Ile);
  finally
    Strona.Hide;
  end;
  if Kod = 0 then begin
    Zamkniety := True;
    ZadaniaPrzekazane := Ile;
  end else if Opis <> '' then
    Result := Opis
  else
    Result := 'Nie udało się zapisać zadań SzyfroWizera (kod ' + IntToStr(Kod) + '). Zamknij program i spróbuj ponownie.';
end;

procedure CurStepChanged(Krok: TSetupStep);
begin
  if Krok = ssPostInstall then Gotowe := True;
end;

{ Anulowana albo nieudana instalacja: zadania podejmuje poprzednia wersja. }
procedure DeinitializeSetup;
var
  Kod: Integer;
begin
  if Zamkniety and not Gotowe and SaZadania and FileExists(ExpandConstant('{app}\{#Exe}')) then
    Exec(ExpandConstant('{app}\{#Exe}'), '', '', SW_SHOWNORMAL, ewNoWait, Kod);
end;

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
