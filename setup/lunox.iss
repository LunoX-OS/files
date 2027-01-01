; Gemeinsame Vorlage fuer das Setup der Lunox-Programme. Nicht direkt uebersetzen, sondern deck.iss usw.
; Geschrieben fuer Inno Setup 7.0.2. Was hier passiert und was das Programm dafuer koennen muss: README.md
;
; Vorher festzulegen: Name, Kennung, Exe (Pfad der fertigen exe), Symbol
; Auf Wunsch: Sperre (Name, an dem das Programm merkt, dass es schon laeuft, mehrere mit Komma), Meldet (Kennung vor „-bereit“ und „-setup“, wenn sie anders heisst), StartMit (Angabe, die bei jedem Start vorn steht), Autostart2 (zweiter Eintrag beim Start mit Windows), VorDemEntfernen (Angabe fuer das Programm),
;             Klassen (Schluessel unter HKCU\Software\Classes, mit | getrennt, die das Programm auf sich umstellen kann. Beim Entfernen geht weg, was dann noch auf die exe zeigt),
;             Helfer (Fensterklasse eines Teils, der als eigener Prozess aus derselben exe laeuft und das Programm ueberlebt), HelferName und HelferStart (Angabe, die ihn startet) gehoeren dazu,
;             Zumachen (Fensterklassen, mit | getrennt. Beim Entfernen bekommt eine nach der anderen ein gewoehnliches Schliessen, damit sich das Programm selbst beendet),
;             Karten (Ordner mit geladenen Strassenkarten. Beim Entfernen wird gefragt, ob sie mit weg sollen. Vorgabe: Nein),
;             Signieren (Name des Signierwerkzeugs), Probe (eigener Name, beruehrt das echte Programm nicht)

#if Ver < EncodeVer(7, 0, 0)
  #error Diese Vorlage braucht Inno Setup 7
#endif
#if GetStringFileInfo(Exe, "InternalName") != Kennung
  #error Die exe gehoert zu einem anderen Programm
#endif
#define Fassung GetVersionNumbersString(Exe)
#ifndef Meldet
  #define Meldet Kennung
#endif
#ifndef StartMit
  #define StartMit ""
#endif
#ifndef Sperre
  #define Sperre "Local\" + Kennung
#endif
#ifndef HelferStart
  #define HelferStart ""
#endif
#ifdef Probe
  #define Zeigt Name + " Probe"
  #define Id Kennung + "-Probe"
#else
  #define Zeigt Name
  #define Id Kennung
#endif

[Setup]
AppId={#Id}
AppName={#Zeigt}
AppVersion={#Fassung}
AppVerName={#Zeigt}
AppPublisher=LunoX OS
; Alle Lunox-Programme liegen nebeneinander, daran finden sie sich gegenseitig
DefaultDirName={autopf}\Lunox OS
DirExistsWarning=no
DisableProgramGroupPage=yes
; Je Programm ein eigener Ordner, sonst teilen sich alle ein „Entfernen“
UninstallFilesDir={app}\Entfernen\{#Id}
UninstallDisplayIcon={app}\{#Zeigt}.exe
; Ohne Adminrechte: Mit ihnen liefe auch das Programm danach als Admin
PrivilegesRequired=lowest
MinVersion=10.0
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Das Setup selbst bleibt 32 Bit: TStart unten braeuchte sonst Fuellfelder
SetupArchitecture=x86
; Das Programm macht sich selbst zu. Von aussen geschlossen koennte Ungespeichertes verloren gehen.
CloseApplications=no
RestartApplications=no
SetupIconFile={#Symbol}
OutputDir=ausgabe
OutputBaseFilename={#Zeigt} Setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern dynamic
; Daran erkennt das Programm sein Setup. InternalName laesst sich bei Inno nicht setzen.
VersionInfoVersion={#Fassung}
VersionInfoOriginalFileName={#Id} Setup.exe
#ifdef Signieren
SignTool={#Signieren}
SignedUninstaller=yes
#endif

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[CustomMessages]
de.NochOffen=%1 läuft noch oder lässt sich hier nicht ersetzen. Beende es, auch neben der Uhr, und versuch es dann noch einmal. Es wurde nichts geändert.
en.NochOffen=%1 is still running or cannot be replaced here. Quit it, including the icon next to the clock, then try again. Nothing has been changed.
#ifdef Helfer
de.AuchHelfer=%n%nAuch „{#HelferName}“ muss dafür zu sein.
en.AuchHelfer=%n%n“{#HelferName}” has to be closed as well.
#endif
de.KeineKopie=Von der jetzigen Version ließ sich keine Sicherung anlegen. Es wurde nichts geändert.
en.KeineKopie=The current version could not be backed up. Nothing has been changed.
de.ErsterStart=%1 startet. Auf langsamen PCs dauert das beim ersten Mal bis zu 3 Minuten.
en.ErsterStart=%1 is starting. On slow PCs the first start can take up to 3 minutes.
de.WiederAlt=Die neue Version von %1 startet auf diesem PC nicht. Du hast wieder die vorherige.
en.WiederAlt=The new version of %1 does not start on this PC. The previous one is back in place.
de.StartetNicht=%1 ist installiert, zeigt aber kein Fenster.
en.StartetNicht=%1 is installed but did not show a window.
de.AltFehlt=Die neue Version von %1 startet nicht, und die vorherige ließ sich nicht zurücklegen. Sie liegt hier: %2
en.AltFehlt=The new version of %1 does not start, and the previous one could not be put back. You can find it here: %2
#ifdef Karten
de.KartenWeg=Auf diesem PC liegen noch %1 MB Straßenkarten, die du mit %2 geladen hast:%n%3%n%nSollen sie auch gelöscht werden? Bei „Nein“ bleiben sie für später liegen.
en.KartenWeg=This PC still has %1 MB of street maps that you downloaded with %2:%n%3%n%nDelete them as well? Choose “No” to keep them for later.
de.KartenDa=Einige Straßenkarten ließen sich nicht löschen. Sie liegen hier: %1
en.KartenDa=Some street maps could not be deleted. You can find them here: %1
#endif

[Dirs]
; Beim Entfernen leer? Dann auch weg, egal welches Programm den Ordner angelegt hat. Mit Dateien darin bleibt er.
Name: "{app}"; Flags: uninsalwaysuninstall
Name: "{app}\Entfernen"; Flags: uninsalwaysuninstall
; Muss zuletzt stehen: Beim Entfernen geht es von hinten nach vorn, und nach einem Update kaeme dieser sonst zu spaet dran
Name: "{app}\Entfernen\{#Id}"; Flags: uninsalwaysuninstall

[Files]
Source: "{#Exe}"; DestDir: "{app}"; DestName: "{#Zeigt}.exe"; Flags: ignoreversion

[Icons]
; Nur beim ersten Mal: Wer den Eintrag spaeter wegnimmt, bekommt ihn mit einem Update nicht zurueck
Name: "{autoprograms}\{#Zeigt}"; Filename: "{app}\{#Zeigt}.exe"; Check: Erstmals

[Registry]
; Den Start mit Windows schaltet das Programm selbst. Hier geht nur der Eintrag mit weg.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "{#Zeigt}"; Flags: dontcreatekey uninsdeletevalue
#ifdef Autostart2
#ifndef Probe
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "{#Autostart2}"; Flags: dontcreatekey uninsdeletevalue
#endif
#endif

[UninstallDelete]
; Den Eintrag kann auch das Programm selbst angelegt haben
Type: files; Name: "{autoprograms}\{#Zeigt}.lnk"

[Code]
const
  EREIGNIS_SETZEN = 2;      // EVENT_MODIFY_STATE
  START_ANGABEN = $540;     // SEE_MASK_NOCLOSEPROCESS, NOASYNC, FLAG_NO_UI
  EINGETRETEN = 0;          // WAIT_OBJECT_0
  KEIN_FENSTER = 20;        // eigener Endwert des Setups
  SCHLIESSEN = $10;         // WM_CLOSE

type
  // SHELLEXECUTEINFOW, 32 Bit: 15 Felder zu 4 Byte
  TStart = record
    cbSize: DWORD;
    fMask: DWORD;
    Fenster: HWND;
    Verb: String;
    Datei: String;
    Angaben: String;
    Ordner: String;
    nShow: Integer;
    hInstApp: THandle;
    lpIDList: DWORD;
    lpClass: String;
    hkeyClass: THandle;
    dwHotKey: DWORD;
    hMonitor: THandle;
    Prozess: THandle;
  end;
  // MSG, 32 Bit
  TNachricht = record
    Fenster: HWND;
    Art: DWORD;
    W, L: DWORD;
    Zeit: DWORD;
    X, Y: Integer;
  end;

function ShellExecuteEx(var S: TStart): BOOL; external 'ShellExecuteExW@shell32.dll stdcall';
function CreateEvent(Schutz: DWORD; VonHand, Gesetzt: BOOL; Name: String): THandle; external 'CreateEventW@kernel32.dll stdcall';
function OpenEvent(Recht: DWORD; Erben: BOOL; Name: String): THandle; external 'OpenEventW@kernel32.dll stdcall';
function SetEvent(H: THandle): BOOL; external 'SetEvent@kernel32.dll stdcall';
function ResetEvent(H: THandle): BOOL; external 'ResetEvent@kernel32.dll stdcall';
function WaitForSingleObject(H: THandle; Ms: DWORD): DWORD; external 'WaitForSingleObject@kernel32.dll stdcall';
function TerminateProcess(H: THandle; Wert: DWORD): BOOL; external 'TerminateProcess@kernel32.dll stdcall';
function CloseHandle(H: THandle): BOOL; external 'CloseHandle@kernel32.dll stdcall';
function GetCurrentProcessId: DWORD; external 'GetCurrentProcessId@kernel32.dll stdcall';
function GetProcessId(H: THandle): DWORD; external 'GetProcessId@kernel32.dll stdcall';
function GetWindowThreadProcessId(H: HWND; var Pid: DWORD): DWORD; external 'GetWindowThreadProcessId@user32.dll stdcall';
function FindWindowEx(Eltern, Nach: HWND; Klasse: String; Titel: DWORD): HWND; external 'FindWindowExW@user32.dll stdcall';
function PeekMessage(var M: TNachricht; H: HWND; Von, Bis, Weg: DWORD): BOOL; external 'PeekMessageW@user32.dll stdcall';
function TranslateMessage(var M: TNachricht): BOOL; external 'TranslateMessage@user32.dll stdcall';
function DispatchMessage(var M: TNachricht): DWORD; external 'DispatchMessageW@user32.dll stdcall';
function IsWindowVisible(H: HWND): BOOL; external 'IsWindowVisible@user32.dll stdcall';

var
  Exe, Alt: String;
  // Die alte Fassung liegt als geprüfte Kopie in Alt
  Gesichert: Boolean;
  // Nichts mehr zurueckzulegen und nichts mehr zu starten
  Erledigt: Boolean;
  Neu: Boolean;
  // Hier geschlossen. Geht danach etwas schief, muss er wieder an
  HelferZu: Boolean;
  Endwert: Integer;
  Schluss: String;

// Das Programm hat dieses Setup gestartet, um zu wechseln, und ist dafuer zugegangen
function Wechsel: Boolean;
begin
  Result := ExpandConstant('{param:WECHSEL|0}') = '1';
end;
// Pruefungen mit eigenem Ordner haben eine eigene Kennung
function Ereignis(Zusatz: String): String;
begin
  Result := 'Local\' + ExpandConstant('{param:KENNUNG|{#Meldet}}') + '-' + Zusatz;
end;
// Laeuft das Programm noch, auch aus einem anderen Ordner? Mit --nach prueft es das selbst nicht,
// und zwei zugleich duerfen nie an dieselben Daten.
function Laeuft: Boolean;
begin
#ifdef Probe
  // Das echte Programm darf waehrend der Probe weiterlaufen
  Result := CheckForMutexes('Local\' + ExpandConstant('{param:KENNUNG|}'));
#else
  Result := CheckForMutexes('{#Sperre}');
#endif
end;
function Erstmals: Boolean;
begin
  Result := Neu;
end;

// Benutzt noch jemand die exe? Eine laufende gibt Windows nicht zum Schreiben her.
function Frei(Datei: String): Boolean;
var
  F: TFileStream;
begin
  Result := not FileExists(Datei);
  if not Result then try
    F := TFileStream.Create(Datei, fmOpenReadWrite or fmShareExclusive);
    F.Free;
    Result := True;
  except
    Result := False;
  end;
end;
// 0: laeuft nicht
function HelferFenster: HWND;
var
  Klasse: String;
begin
  Klasse := '';
#ifdef Probe
  // Der echte darf waehrend der Probe weiterlaufen
  Klasse := ExpandConstant('{param:HELFER|}');
#elif defined(Helfer)
  Klasse := '{#Helfer}';
#endif
  Result := 0;
  if Klasse <> '' then Result := FindWindowByClassName(Klasse);
end;
// Wartet, bis das Programm zu ist, und macht dann seinen Helfer zu. Vorher nicht: Laeuft es weiter, bleibt alles, wie es war.
// Fuer ihn ist das ein gewoehnliches Schliessen, ausgeschaltet ist er damit nicht.
function Geschlossen(Datei: String; Sekunden: Integer): Boolean;
var
  H: HWND;
  N: Integer;
begin
  Result := False;
  for N := 0 to Sekunden * 5 do begin
    if N > 0 then Sleep(200);
    if Laeuft then Continue;
    H := HelferFenster;
    if H <> 0 then begin
      HelferZu := True;
      PostMessage(H, SCHLIESSEN, 0, 0);
    end else if Frei(Datei) then begin
      Result := True;
      Break;
    end;
  end;
end;
function NochOffen: String;
begin
  Result := FmtMessage(CustomMessage('NochOffen'), ['{#Zeigt}']);
#ifdef Helfer
  // Ist das Programm zu, geht der Helfer sonst von selbst zu. Nur wenn nicht, muss jemand Hand anlegen.
  if not Laeuft and (HelferFenster <> 0) then Result := Result + CustomMessage('AuchHelfer');
#endif
end;
function Gleich(A, B: String): Boolean;
begin
  try
    Result := GetSHA256OfFile(A) = GetSHA256OfFile(B);
  except
    Result := False;
  end;
end;
function Kopieren(Von, Nach: String): Boolean;
begin
  Result := CopyFile(Von, Nach, False) and Gleich(Von, Nach);
end;

// 0: ging nicht
function Starten(Angaben: String): THandle;
var
  S: TStart;
begin
  S.cbSize := SizeOf(S);
  S.fMask := START_ANGABEN;
  S.Verb := 'open';
  S.Datei := Exe;
  S.Angaben := '{#StartMit} ' + Angaben + ' ' + ExpandConstant('{param:MIT|}');
  S.Ordner := ExtractFileDir(Exe);
  S.nShow := SW_SHOWNORMAL;
  Result := 0;
  if ShellExecuteEx(S) then Result := S.Prozess;
end;
procedure HelferWiederAn;
var
  P: THandle;
begin
  if not HelferZu or not FileExists(Exe) then Exit;
  P := Starten('{#HelferStart}');
  if P <> 0 then CloseHandle(P);
end;
// Zeigt dieses Programm gerade eine Meldung, zum Beispiel warum es nicht starten kann?
function Meldung(P: THandle): Boolean;
var
  H: HWND;
  Pid: DWORD;
begin
  Result := False;
  H := 0;
  repeat
    H := FindWindowEx(0, H, '#32770', 0);
    if H <> 0 then begin
      GetWindowThreadProcessId(H, Pid);
      if IsWindowVisible(H) then Result := Pid = GetProcessId(P);
    end;
  until Result or (H = 0);
end;
// Startet die neue Fassung und wartet, bis sie ihr Fenster meldet. Sonst geht genau dieser Versuch wieder zu.
// Haelt das Fenster des Setups am Leben, sonst schreibt Windows nach 5 Sekunden „Keine Rueckmeldung“ dran
procedure Weiterlaufen;
var
  M: TNachricht;
begin
  while PeekMessage(M, 0, 0, 0, 1) do begin  // PM_REMOVE
    TranslateMessage(M);
    DispatchMessage(M);
  end;
end;
function StehtFenster: Boolean;
var
  E, P: THandle;
  N: Integer;
begin
  Result := False;
  E := CreateEvent(0, True, False, Ereignis('bereit'));
  if E = 0 then Exit;
  ResetEvent(E);
  P := Starten('--nach ' + IntToStr(GetCurrentProcessId));
  if P <> 0 then begin
    N := 0;
    // Gesperrt, damit in dieser Zeit niemand abbricht oder schliesst
    WizardForm.Enabled := False;
    WizardForm.StatusLabel.Caption := FmtMessage(CustomMessage('ErsterStart'), ['{#Zeigt}']);
    WizardForm.FilenameLabel.Caption := '';
    WizardForm.ProgressGauge.Style := npbstMarquee;
    repeat
      Weiterlaufen;
      Result := WaitForSingleObject(E, 50) = EINGETRETEN;
      // Bis zu 180 Sekunden: Zwei Kerne ohne Grafikkarte brauchen lange bis zum ersten Bild. Solange jemand den Grund liest, laeuft die Zeit nicht.
      if not Meldung(P) then N := N + 1;
    until Result or (N >= 3600) or (WaitForSingleObject(P, 0) = EINGETRETEN);
    WizardForm.ProgressGauge.Style := npbstNormal;
    WizardForm.Enabled := True;
    if not Result then begin
      TerminateProcess(P, 1);
      WaitForSingleObject(P, 5000);
    end;
    CloseHandle(P);
  end;
  CloseHandle(E);
end;
procedure SicherungWeg;
begin
  if Gesichert and DeleteFile(Alt) then RemoveDir(ExtractFileDir(Alt));
end;
// Der einzige Weg zurueck, egal woran es lag. Angabe: was die alte Fassung wissen soll
procedure Zurueck(Angabe: String);
var
  P: THandle;
  Weg: String;
begin
  Erledigt := True;
  if Gesichert and not Gleich(Alt, Exe) then begin
    // Hat die neue Fassung schon einen Helfer gestartet, haelt der die exe fest. Unter diesem Namen raeumt das Programm sie spaeter weg.
    if not Frei(Exe) and not Geschlossen(Exe, 10) then begin
      Weg := ExpandConstant('{app}\{#Zeigt} (neu).exe');
      DeleteFile(Weg);
      RenameFile(Exe, Weg);
    end;
    if not Kopieren(Alt, Exe) then begin
      Schluss := FmtMessage(CustomMessage('AltFehlt'), ['{#Zeigt}', Alt]);
      MsgBox(Schluss, mbCriticalError, MB_OK);
      Exit;
    end;
  end;
  SicherungWeg;
  if Wechsel and FileExists(Exe) then begin
    P := Starten(Angabe);
    if P <> 0 then CloseHandle(P);
  end else HelferWiederAn;
end;

function InitializeSetup: Boolean;
var
  E: THandle;
begin
  if Wechsel then begin
    // Bricht noch vor der ersten Seite etwas ab, muss das Programm trotzdem wieder aufgehen
    Exe := AddBackslash(ExpandConstant('{param:DIR|}')) + '{#Zeigt}.exe';
    // Erst jetzt darf es zugehen: Vorher koennte ein Schutzprogramm das Setup noch aufhalten
    E := OpenEvent(EREIGNIS_SETZEN, False, Ereignis('setup'));
    if E <> 0 then begin
      SetEvent(E);
      CloseHandle(E);
    end;
  end;
  Result := True;
#ifdef Probe
  Result := (ExpandConstant('{param:KENNUNG|}') <> '') and ((Pos('--ordner ', ExpandConstant('{param:MIT|}')) > 0) or (CompareText(GetEnv('APPDATA'), ExpandConstant('{userappdata}')) <> 0));
  if not Result then MsgBox('Probe nur mit /KENNUNG=... und eigenem Ordner (/MIT="--ordner ..." oder APPDATA), sonst benutzt sie die echten Daten.', mbError, MB_OK);
#endif
end;
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Warten: Integer;
begin
  Exe := ExpandConstant('{app}\{#Zeigt}.exe');
  Alt := ExpandConstant('{app}\Vorige\{#Zeigt}.exe');
  Neu := not FileExists(Exe);
  Result := '';
  Warten := 3;
  if Wechsel then Warten := 60;
  if not Geschlossen(Exe, Warten) then
    Result := NochOffen
  else if not Neu then begin
    Gesichert := ForceDirectories(ExtractFileDir(Alt)) and Kopieren(Exe, Alt);
    if not Gesichert then Result := CustomMessage('KeineKopie');
  end;
end;
procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep <> ssPostInstall then Exit;
  // Daran erkennt das gemeinsame Setup, welches Entfernen hier liegt, auch wenn die Fassung des Programms dieselbe ist
  RegWriteDWordValue(HKCU64, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{#Id}_is1', 'Lunox Setup', 2);
  if StehtFenster then begin
    Erledigt := True;
    SicherungWeg;
  end else begin
    Endwert := KEIN_FENSTER;
    if Gesichert then begin
      Schluss := FmtMessage(CustomMessage('WiederAlt'), ['{#Zeigt}']);
      Zurueck('--nicht-gestartet {#Fassung}');
    end else begin
      Schluss := FmtMessage(CustomMessage('StartetNicht'), ['{#Zeigt}']);
      Erledigt := True;
    end;
  end;
end;
procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID = wpFinished) and (Schluss <> '') then WizardForm.FinishedLabel.Caption := Schluss;
end;
function GetCustomSetupExitCode: Integer;
begin
  Result := Endwert;
end;
// Kommt immer, auch nach Abbruch oder Fehler
procedure DeinitializeSetup;
begin
  if not Erledigt and (Exe <> '') then Zurueck('');
end;

#ifdef Klassen
procedure SHChangeNotify(Was: Integer; Art: DWORD; A, B: DWORD); external 'SHChangeNotify@shell32.dll stdcall';
// Normalerweise hat VorDemEntfernen schon alles zurueckgestellt. Fehlt die exe oder ging das schief, zeigten Ordner sonst auf nichts.
// Was hier noch auf genau diese exe zeigt, geht weg, dann gilt wieder die Vorgabe von Windows. Anderes bleibt.
procedure KlassenWeg;
var
  Basis, S, Wert: String;
  Teile: TArrayOfString;
  N: Integer;
  Weg: Boolean;
begin
#ifdef Probe
  // Nur an einem eigenen Schluessel, nie an der echten Zuordnung
  Basis := ExpandConstant('{param:KLASSEN|}');
  if (Basis = '') or (Pos('software\classes', Lowercase(Basis)) > 0) then Exit;
#else
  Basis := 'Software\Classes';
#endif
  Weg := False;
  Teile := StringSplit('{#Klassen}', ['|'], stExcludeEmpty);
  for N := 0 to GetArrayLength(Teile) - 1 do begin
    S := Basis + '\' + Teile[N];
    // HKCU64: CLSID gibt es fuer 32 Bit noch einmal getrennt
    if RegQueryStringValue(HKCU64, S + '\command', '', Wert) and (Pos('"' + Lowercase(Exe) + '"', Lowercase(Wert)) = 1) and RegDeleteKeyIncludingSubkeys(HKCU64, S) then begin
      Weg := True;
      S := ExtractFileDir(S);
      while (CompareText(S, Basis) <> 0) and RegDeleteKeyIfEmpty(HKCU64, S) do S := ExtractFileDir(S);
    end;
  end;
  if Weg then SHChangeNotify($08000000, 0, 0, 0);  // SHCNE_ASSOCCHANGED
end;
#endif
#ifdef Karten
// Alle Dateien dieser Art im Ordner, in MB
function KartenMB(Ordner, Art: String): Integer;
var
  F: TFindRec;
  Summe: Int64;
begin
  Summe := 0;
  if FindFirst(Ordner + '\' + Art, F) then
    try
      repeat
        if F.Attributes and FILE_ATTRIBUTE_DIRECTORY = 0 then Summe := Summe + Int64(F.SizeHigh) * 4294967296 + F.SizeLow;
      until not FindNext(F);
    finally
      FindClose(F);
    end;
  // Aufgerundet: Auch eine kleine soll auffallen
  Result := (Summe + 1048575) div 1048576;
end;
// Nur die eigenen Dateien im eigenen Ordner. Hat jemand einen anderen gewaehlt, bleibt dort alles liegen.
// Ohne Fenster (/SUPPRESSMSGBOXES) gilt Nein.
procedure KartenFragen;
var
  Ordner: String;
  MB: Integer;
begin
#ifdef Probe
  // Nie an den echten Karten
  Ordner := RemoveBackslashUnlessRoot(ExpandConstant('{param:KARTEN|}'));
  if (Ordner = '') or (Pos('\lunox-pc', Lowercase(Ordner)) > 0) then Exit;
#else
  Ordner := ExpandConstant('{#Karten}');
#endif
  MB := KartenMB(Ordner, '*.pmtiles') + KartenMB(Ordner, '*.pmtiles.teil');
  if MB = 0 then Exit;
  if SuppressibleMsgBox(FmtMessage(CustomMessage('KartenWeg'), [IntToStr(MB), '{#Zeigt}', Ordner]), mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) <> IDYES then Exit;
  DelTree(Ordner + '\*.pmtiles', False, True, False);
  DelTree(Ordner + '\*.pmtiles.teil', False, True, False);
  DelTree(Ordner + '\*.pmtiles.summe', False, True, False);
  // Nur, wenn er jetzt leer ist
  RemoveDir(Ordner);
  if KartenMB(Ordner, '*.pmtiles') > 0 then SuppressibleMsgBox(FmtMessage(CustomMessage('KartenDa'), [Ordner]), mbInformation, MB_OK, IDOK);
end;
#endif
#ifdef Zumachen
// BOOL ist in Inno kein Boolean
function Zusehen(H: HWND): Boolean;
begin
  if IsWindowVisible(H) then Result := True else Result := False;
end;
// Wie ein Klick auf das X: Das Programm speichert selbst und darf auch Nein sagen, wenn noch etwas Ungespeichertes offen ist.
// Deshalb jede nur einmal bitten, ein zweites Mal hiesse „trotzdem“. Falsch: Es will offen bleiben.
function VonSelbstZu: Boolean;
var
  Teile: TArrayOfString;
  H: HWND;
  I, N: Integer;
  Sichtbar: Boolean;
begin
  Result := False;
  Teile := StringSplit('{#Zumachen}', ['|'], stExcludeEmpty);
  for I := 0 to GetArrayLength(Teile) - 1 do begin
    H := FindWindowByClassName(Teile[I]);
    if H = 0 then Continue;
    Sichtbar := Zusehen(H);
    PostMessage(H, SCHLIESSEN, 0, 0);
    // Eine laufende Aufnahme wird dabei noch fertig geschrieben
    for N := 1 to 75 do begin
      if FindWindowByClassName(Teile[I]) = 0 then Break;
      // Nur weggelegt („Beim Schliessen weiterlaufen“): Darauf zu warten bringt nichts
      if Sichtbar and (N > 25) and not Zusehen(H) then Exit;
      Sleep(200);
    end;
    if FindWindowByClassName(Teile[I]) <> 0 then Exit;
  end;
  Result := True;
end;
#endif
// Erst nach der Rueckfrage: Wer dort abbricht, behaelt alles, wie es war
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
#if defined(VorDemEntfernen) && !defined(Probe)
var
  Wert: Integer;
#endif
begin
  if CurUninstallStep <> usUninstall then Exit;
  Exe := ExpandConstant('{app}\{#Zeigt}.exe');
#if defined(Zumachen) && !defined(Probe)
  if not VonSelbstZu then begin
    SuppressibleMsgBox(NochOffen, mbError, MB_OK, IDOK);
    Abort;
  end;
#endif
#if defined(VorDemEntfernen) && !defined(Probe)
  // Nie in der Probe: Es stellt Windows wirklich um. Das Programm beendet damit auch, was von ihm noch laeuft.
  Exec(Exe, '{#VorDemEntfernen}', '', SW_HIDE, ewWaitUntilTerminated, Wert);
#endif
  if not Frei(Exe) and not Geschlossen(Exe, 10) then begin
    HelferWiederAn;
    SuppressibleMsgBox(NochOffen, mbError, MB_OK, IDOK);
    Abort;
  end;
#ifdef Klassen
  KlassenWeg;
#endif
#ifdef Karten
  KartenFragen;
#endif
end;
