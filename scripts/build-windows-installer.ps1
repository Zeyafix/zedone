#Requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('nightly', 'stable')][string]$Channel,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$Compiler,
    [string]$OutputDirectory = '.reports/windows-packages'
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64') { throw 'Windows x64 is required.' }
if ($Version -notmatch '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' -or @($Version.Split('.') | Where-Object { [long]$_ -gt 65535 }).Count) { throw 'Version must contain four integers from 0 to 65535 without leading zeroes.' }
$repository = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$compilerPath = (Resolve-Path -LiteralPath $Compiler).Path
$outputRoot = [IO.Path]::GetFullPath((Join-Path $repository $OutputDirectory))
$buildRoot = Join-Path $outputRoot "$Channel-$Version"
if (Test-Path -LiteralPath $buildRoot) { throw 'Build directory already exists; use a new output directory.' }
New-Item -ItemType Directory -Path $buildRoot -Force | Out-Null
$identity = (Get-Content -LiteralPath (Join-Path $repository 'packaging/windows/channels.json') -Raw | ConvertFrom-Json).$Channel
$versions = Get-Content -LiteralPath (Join-Path $repository 'scripts/environment-versions.json') -Raw | ConvertFrom-Json
function Invoke-Checked([string]$Program, [string[]]$Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Program failed with exit code $LASTEXITCODE" }
}
$previousChannel = $env:ZEDONE_PACKAGE_CHANNEL
$previousVersion = $env:ZEDONE_PACKAGE_VERSION
$previousUpdateKey = $env:ZEDONE_PACKAGE_UPDATE_PUBLIC_KEY
$previousTarget = $env:CARGO_TARGET_DIR
$previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
$previousPayload = $env:ZEDONE_INNO_PAYLOAD
$previousTemp = $env:TEMP
$previousTmp = $env:TMP
Push-Location $repository
try {
    $buildTemp = Join-Path $buildRoot 'tmp'
    New-Item -ItemType Directory -Path $buildTemp | Out-Null
    $env:TEMP = $buildTemp
    $env:TMP = $buildTemp
    $env:ZEDONE_PACKAGE_CHANNEL = $Channel
    $env:ZEDONE_PACKAGE_VERSION = $Version
    if ($env:ZEDONE_PACKAGE_UPDATE_PUBLIC_KEY -and $env:ZEDONE_PACKAGE_UPDATE_PUBLIC_KEY -notmatch '^[0-9a-fA-F]{64}$') {
        throw 'ZEDONE_PACKAGE_UPDATE_PUBLIC_KEY must be a 64-character hex Ed25519 public key.'
    }
    if ($env:ZEDONE_PACKAGE_UPDATE_PUBLIC_KEY) {
        $env:ZEDONE_PACKAGE_UPDATE_PUBLIC_KEY = $env:ZEDONE_PACKAGE_UPDATE_PUBLIC_KEY.ToLowerInvariant()
    }
    Invoke-Checked bun @('scripts/package-notices.mjs')
    $env:CARGO_TARGET_DIR = Join-Path $repository 'target/windows-package'
    $env:CARGO_ENCODED_RUSTFLAGS = '-C' + [char]31 + 'target-feature=+crt-static'
    Invoke-Checked cargo @('rustc', '--manifest-path', 'shell/Cargo.toml', '--locked', '--offline', '--release', '--target', 'x86_64-pc-windows-msvc', '--bin', 'zedone-desktop', '--', '-C', 'link-arg=/Brepro', '-C', 'link-arg=/INCREMENTAL:NO')
    $payload = Join-Path $buildRoot 'payload'
    New-Item -ItemType Directory -Path $payload | Out-Null
    $binary = Join-Path $payload 'zedone-desktop.exe'
    Copy-Item -LiteralPath (Join-Path $env:CARGO_TARGET_DIR 'x86_64-pc-windows-msvc/release/zedone-desktop.exe') -Destination $binary
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    $dumpbin = & $vswhere -latest -products '*' -find 'VC/Tools/MSVC/**/bin/Hostx64/x64/dumpbin.exe' | Select-Object -First 1
    if (-not $dumpbin) { throw 'MSVC dumpbin is required to verify distributable dependencies.' }
    $dependencyOutput = & $dumpbin /DEPENDENTS $binary
    if ($LASTEXITCODE -ne 0) { throw 'Dependency inspection failed.' }
    $dependencyOutput | Set-Content -LiteralPath (Join-Path $buildRoot 'dependencies.log')
    $imports = @($dependencyOutput | Where-Object { $_ -match '^\s+[a-zA-Z0-9_.-]+\.dll\s*$' } | ForEach-Object { $_.Trim().ToLowerInvariant() } | Sort-Object -Unique)
    $allowed = Get-Content (Join-Path $repository 'packaging/windows/system-dlls.json') -Raw | ConvertFrom-Json
    if (-not $imports.Count -or @($imports | Where-Object { $_ -notin $allowed }).Count) { throw 'Package imports an unexpected DLL; inspect dependencies.log before changing the Windows system allowlist.' }
    Invoke-Checked bun @('scripts/check-native-artifacts.mjs', '--windows', $binary)
    $information = & $binary --installation-info | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or $information.channel -ne $Channel -or $information.version -ne $Version -or $information.identity.app_id -ne $identity.app_id -or $information.identity.http_port -ne $identity.http_port) { throw 'Compiled package identity mismatch.' }
    Invoke-Checked $compilerPath @('/Qp', "/DPackageId=$($identity.app_id)", "/DPackageName=$($identity.name)", "/DChannelDirectory=$($identity.directory)", "/DPackageChannel=$Channel", "/DPackageVersion=$Version", "/DSourceRoot=$repository", "/DPayloadDirectory=$payload", "/DOutputDirectory=$buildRoot", (Join-Path $repository 'packaging/windows/zedone.iss'))
    $installer = Join-Path $buildRoot "ZeDone-$Channel-$Version-windows-x64.exe"
    $env:ZEDONE_INNO_PAYLOAD = Join-Path $buildRoot 'zedone-setup-payload.exe'
    $iconRes = Join-Path $buildTemp 'zedone-icon.res'
    $icoBytes = [IO.File]::ReadAllBytes((Join-Path $repository 'packaging/icons/ZeDone.ico'))
    if ($icoBytes.Length -lt 6 -or [BitConverter]::ToUInt16($icoBytes, 0) -ne 0 -or [BitConverter]::ToUInt16($icoBytes, 2) -ne 1) { throw 'Invalid packaging/icons/ZeDone.ico.' }
    $icoCount = [int][BitConverter]::ToUInt16($icoBytes, 4)
    if ($icoCount -lt 1 -or $icoBytes.Length -lt (6 + $icoCount * 16)) { throw 'Truncated packaging/icons/ZeDone.ico.' }
    $resStream = [IO.MemoryStream]::new()
    $resWriter = [IO.BinaryWriter]::new($resStream)
    try {
        $resWriter.Write([uint32]0)
        $resWriter.Write([uint32]32)
        $resWriter.Write([uint16]0xFFFF)
        $resWriter.Write([uint16]0)
        $resWriter.Write([uint16]0xFFFF)
        $resWriter.Write([uint16]0)
        $resWriter.Write([uint32]0)
        $resWriter.Write([uint16]0)
        $resWriter.Write([uint16]0)
        $resWriter.Write([uint32]0)
        $resWriter.Write([uint32]0)
        $groupStream = [IO.MemoryStream]::new()
        $groupStream.Write($icoBytes, 0, 6)
        for ($idx = 0; $idx -lt $icoCount; $idx++) {
            $base = 6 + $idx * 16
            $imgSize = [int][BitConverter]::ToUInt32($icoBytes, $base + 8)
            $imgOffset = [int][BitConverter]::ToUInt32($icoBytes, $base + 12)
            $imgId = [uint16]($idx + 1)
            $resWriter.Write([uint32]$imgSize)
            $resWriter.Write([uint32]32)
            $resWriter.Write([uint16]0xFFFF)
            $resWriter.Write([uint16]3)
            $resWriter.Write([uint16]0xFFFF)
            $resWriter.Write($imgId)
            $resWriter.Write([uint32]0)
            $resWriter.Write([uint16]0x1030)
            $resWriter.Write([uint16]0)
            $resWriter.Write([uint32]0)
            $resWriter.Write([uint32]0)
            $resWriter.Write($icoBytes, $imgOffset, $imgSize)
            $pad = (4 - ($imgSize -band 3)) -band 3
            for ($p = 0; $p -lt $pad; $p++) { $resWriter.Write([byte]0) }
            $groupStream.Write($icoBytes, $base, 12)
            $groupStream.Write([BitConverter]::GetBytes($imgId), 0, 2)
        }
        $groupBytes = $groupStream.ToArray()
        $groupStream.Dispose()
        $resWriter.Write([uint32]$groupBytes.Length)
        $resWriter.Write([uint32]32)
        $resWriter.Write([uint16]0xFFFF)
        $resWriter.Write([uint16]14)
        $resWriter.Write([uint16]0xFFFF)
        $resWriter.Write([uint16]1)
        $resWriter.Write([uint32]0)
        $resWriter.Write([uint16]0x1030)
        $resWriter.Write([uint16]0)
        $resWriter.Write([uint32]0)
        $resWriter.Write([uint32]0)
        $resWriter.Write($groupBytes)
        $pad = (4 - ($groupBytes.Length -band 3)) -band 3
        for ($p = 0; $p -lt $pad; $p++) { $resWriter.Write([byte]0) }
        $resWriter.Flush()
        [IO.File]::WriteAllBytes($iconRes, $resStream.ToArray())
    }
    finally {
        $resWriter.Dispose()
        $resStream.Dispose()
    }
    Invoke-Checked rustc @('--edition=2024', '--target=x86_64-pc-windows-msvc', '-C', 'target-feature=+crt-static', '-C', 'link-arg=/Brepro', '-C', 'link-arg=/INCREMENTAL:NO', '-C', "link-arg=$iconRes", '-O', '-o', $installer, 'packaging/windows/setup.rs')
    $receipt = [ordered]@{
        channel = $Channel
        version = $Version
        source = (& git rev-parse HEAD).Trim()
        source_tree = (& git rev-parse 'HEAD^{tree}').Trim()
        dirty = [bool](& git status --porcelain)
        compiler = $versions.windows.inno_setup
        target = 'x86_64-pc-windows-msvc'
        crt = 'static'
        deterministic_link = 'MSVC /Brepro /INCREMENTAL:NO'
        native_imports = $imports
        binary_sha256 = (Get-FileHash -LiteralPath $binary -Algorithm SHA256).Hash.ToLowerInvariant()
        installer_sha256 = (Get-FileHash -LiteralPath $installer -Algorithm SHA256).Hash.ToLowerInvariant()
        identity = $information.identity
    }
    $receipt | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $buildRoot 'receipt.json') -Encoding utf8NoBOM
    Write-Output $installer
}
finally {
    $env:ZEDONE_PACKAGE_CHANNEL = $previousChannel
    $env:ZEDONE_PACKAGE_VERSION = $previousVersion
    $env:ZEDONE_PACKAGE_UPDATE_PUBLIC_KEY = $previousUpdateKey
    $env:CARGO_TARGET_DIR = $previousTarget
    $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
    $env:ZEDONE_INNO_PAYLOAD = $previousPayload
    $env:TEMP = $previousTemp
    $env:TMP = $previousTmp
    Pop-Location
}
