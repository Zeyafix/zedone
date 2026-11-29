#Requires -Version 7.0
[CmdletBinding()]
param([Parameter(Mandatory)][ValidateSet('nightly','stable')][string]$Channel)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'Verify installation from a non-elevated account.' }
$repository = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$identity = (Get-Content (Join-Path $repository 'packaging/windows/channels.json') -Raw | ConvertFrom-Json).$Channel
$program = Join-Path $env:LOCALAPPDATA "Programs/ZeDone/$($identity.directory)/zedone-desktop.exe"
$information = & $program --installation-info | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'Package identity unavailable.' }
$key = "Software/Microsoft/Windows/CurrentVersion/Uninstall/$($identity.app_id)_is1"
$record = Get-ItemProperty -LiteralPath "HKCU:/$key"
if ($record.DisplayName -ne $identity.name -or $record.DisplayVersion -ne $information.version) { throw 'Per-user registration mismatch.' }
if (Test-Path -LiteralPath "HKLM:/$key") { throw 'Unexpected machine-wide registration.' }
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) "$($identity.name).lnk"
if (-not (Test-Path -LiteralPath $shortcut)) { throw 'Start menu shortcut missing.' }
$shell = New-Object -ComObject WScript.Shell
$link = $shell.CreateShortcut($shortcut)
if ([IO.Path]::GetFullPath($link.TargetPath) -ne [IO.Path]::GetFullPath($program) -or $link.Arguments) { throw 'Shortcut target mismatch.' }
$before = & $program --control status | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'Host must already be running for the shortcut re-open check.' }
Start-Process -FilePath $shortcut -WindowStyle Hidden -Wait
$after = & $program --control status | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or $before.url -ne $after.url) { throw 'Shortcut did not reopen the existing host.' }
Write-Output 'Non-elevated account, HKCU registration, no HKLM entry and actual Start menu shortcut re-open passed.'
