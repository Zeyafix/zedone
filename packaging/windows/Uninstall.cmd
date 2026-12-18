@echo off
setlocal
set "ZEDONE_UNINSTALL_ROOT=%~dp0"
set "TMP=%~dp0"
set "TEMP=%~dp0"
set "TMPDIR=%~dp0"
set "SQLITE_TMPDIR=%~dp0"
if not exist "%~dp0unins000.exe" exit /b 1
"%~dp0unins000.exe" %*
exit /b %ERRORLEVEL%
