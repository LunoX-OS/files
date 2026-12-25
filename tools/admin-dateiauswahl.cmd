@echo off
setlocal
cd /d "%SystemRoot%\System32"
set "src=%~dp0..\target\release\flink.exe"
set "dest=%ProgramFiles%\Flink-Dateiauswahl"
if /i "%~1"=="entfernen" goto remove
echo Flink: Admin-Dateiauswahl fuer das aktuelle Konto installieren
powershell.exe -NoProfile -Command "$ErrorActionPreference='Stop'; $id=[Security.Principal.WindowsIdentity]::GetCurrent(); $name='Flink-Dateiauswahl-'+$id.User.Value; if(Test-Path -LiteralPath $env:dest){throw 'Ziel existiert bereits'}; $dir=New-Item -ItemType Directory -Path $env:dest; $exe=Join-Path $dir.FullName 'FlinkDialog.exe'; Copy-Item -LiteralPath $env:src -Destination $exe; if((Get-FileHash -LiteralPath $exe).Hash -ne 'F8B7C2B31BC391129567778CC54795466932F2406E2A936C996C58357D3EE51A'){throw 'Andere Programmversion'}; $action=New-ScheduledTaskAction -Execute $exe -Argument '--admin-dateiauswahl' -WorkingDirectory $dir.FullName; $trigger=New-ScheduledTaskTrigger -AtLogOn -User $id.Name; $principal=New-ScheduledTaskPrincipal -UserId $id.Name -LogonType Interactive -RunLevel Highest; $options=New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries; Register-ScheduledTask -TaskName $name -Action $action -Trigger $trigger -Settings $options -Principal $principal -Description 'Flink-Dateiauswahl fuer Programme mit Administratorrechten'; Start-ScheduledTask -TaskName $name"
exit /b %errorlevel%
:remove
powershell.exe -NoProfile -Command "$ErrorActionPreference='Stop'; $name='Flink-Dateiauswahl-'+[Security.Principal.WindowsIdentity]::GetCurrent().User.Value; $exe=Join-Path $env:dest 'FlinkDialog.exe'; $task=Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue; if($task){if($task.Actions.Execute -ne $exe){throw 'Fremder Eintrag'}; Stop-ScheduledTask -TaskName $name; Unregister-ScheduledTask -TaskName $name -Confirm:$false; Start-Sleep -Seconds 2}; if((Test-Path -LiteralPath $exe) -and (Get-FileHash -LiteralPath $exe).Hash -eq 'F8B7C2B31BC391129567778CC54795466932F2406E2A936C996C58357D3EE51A'){Remove-Item -LiteralPath $exe; [IO.Directory]::Delete($env:dest)}"
exit /b %errorlevel%
