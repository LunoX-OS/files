@echo off
setlocal
rem Stellt die Benutzer-Zuordnung wieder her und beendet den Win+E- und Dialogdienst.
rem Jede gefundene Fassung nimmt nur ihre eigenen Eintraege zurueck, deshalb laeuft jede einmal.
rem Die Kopie im Projekt funktioniert auch bei kaputter Installation.
set "GEFUNDEN="
set "FEHLER="
set "SETUP=%LOCALAPPDATA%\Programs\Lunox OS"
rem Wer im Setup einen anderen Ordner gewaehlt hat, steht in der Apps-Liste
for /f "tokens=2,*" %%a in ('%SystemRoot%\System32\reg.exe query "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Lunox-Files_is1" /v InstallLocation 2^>nul') do if /i "%%a"=="REG_SZ" set "SETUP=%%b"
call :zurueck "%SystemDrive%\Lunox OS\Lunox Files.exe"
call :zurueck "%SETUP%\Lunox Files.exe"
if not defined GEFUNDEN call :zurueck "%~dp0..\target\release\flink.exe"
if not defined GEFUNDEN goto nichts
if defined FEHLER goto failed
echo Jetzt oeffnet Windows wieder Ordner, Win+E und Dateidialoge.
echo Lunox Files bleibt im Startmenue verfuegbar.
if /i not "%~1"=="--still" pause
exit /b 0
:zurueck
if not exist "%~1" exit /b 0
set "GEFUNDEN=1"
start "" /wait "%~1" --zuruecksetzen
if errorlevel 1 set "FEHLER=1"
exit /b 0
:nichts
echo Lunox Files wurde nicht gefunden. Es wurde nichts zurueckgesetzt.
if /i not "%~1"=="--still" pause
exit /b 1
:failed
echo Lunox Files konnte nicht alles zuruecksetzen. Die Sicherung bitte behalten.
if /i not "%~1"=="--still" pause
exit /b 1
