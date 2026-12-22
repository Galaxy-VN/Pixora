# Builds target\release\pixora.exe, then dist\Pixora-<version>-setup.exe (version from Cargo.toml).
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$version = (Select-String -Path "$root\Cargo.toml" -Pattern '^version = "(.+)"' |
    Select-Object -First 1).Matches.Groups[1].Value

cargo build --release --manifest-path "$root\Cargo.toml"
if ($LASTEXITCODE) { exit $LASTEXITCODE }

$iscc = @(
    (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source,
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 not found. Install it: winget install JRSoftware.InnoSetup' }

& $iscc "/DAppVersion=$version" "$PSScriptRoot\pixora.iss"
if ($LASTEXITCODE) { exit $LASTEXITCODE }

# Read by src/update.rs; must be uploaded with every release.
# .NET rather than Get-FileHash, which fails to load when PowerShell 7's PSModulePath is inherited.
$bytes = [IO.File]::ReadAllBytes("$root\target\release\pixora.exe")
$hash = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($bytes))
$hash = $hash.Replace('-', '').ToLowerInvariant()
$json = '{{"version":"{0}","size":{1},"sha256":"{2}"}}' -f $version, $bytes.Length, $hash
[IO.File]::WriteAllText("$root\dist\update.json", $json)
