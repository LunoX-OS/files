@echo off
rem Flink bauen und fuer den eigenen Benutzer installieren (still, ersetzt die alte Version,
rem keine Sicherungskopien). Danach: Startmenue - Flink.
cd /d "%~dp0.."
cargo build --release
if errorlevel 1 (echo Bauen fehlgeschlagen. & pause & exit /b 1)
"target\release\flink.exe" --install
if errorlevel 1 (echo Installation fehlgeschlagen. & pause & exit /b 1)
echo Flink ist installiert und laeuft im Infobereich.
timeout /t 3 >nul
