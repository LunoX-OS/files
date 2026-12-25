@echo off
setlocal
cd /d "%~dp0"
call "%~dp0standard-zuruecksetzen.cmd" --still
if errorlevel 1 goto failed
if not exist "%ProgramFiles%\Flink-Dateiauswahl\FlinkDialog.exe" exit /b 0
powershell.exe -NoProfile -Command "$p=Start-Process -FilePath (Resolve-Path '.\admin-zurueck.cmd').Path -Verb RunAs -Wait -PassThru;exit $p.ExitCode"
if errorlevel 1 goto failed
exit /b 0
:failed
echo Ruecksetzen nicht vollstaendig. Bitte Flink-Fenster schliessen und die Adminabfrage bestaetigen.
pause
exit /b 1
