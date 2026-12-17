# Builds the release app and its installer: target\installer\Janja-rs-Setup-<version>.exe.
# Upload that file to a GitHub release for installed copies to update to it.
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

$version = (Select-String -Path "$root\Cargo.toml" -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches.Groups[1].Value
if (-not $version) { throw "No version in Cargo.toml" }

$helper = Join-Path $root "..\desktop\native\audio-helper\target\release\audio-helper.exe"
if (-not (Test-Path $helper)) { throw "Build desktop\native\audio-helper first (npm run audio-helper in desktop)." }

$cargo = (Get-Command cargo -ErrorAction SilentlyContinue).Source
if (-not $cargo) { $cargo = "$env:USERPROFILE\.cargo\bin\cargo.exe" }

# Cargo and ISCC report progress on stderr, which Windows PowerShell would take for errors.
$ErrorActionPreference = "Continue"
Push-Location $root
try {
    & $cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
} finally {
    Pop-Location
}

$iscc = @(
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6 is not installed." }

& $iscc "/DAppVersion=$version" "$PSScriptRoot\janja-rs.iss"
if ($LASTEXITCODE -ne 0) { throw "ISCC failed" }
Write-Host "Installer: $root\target\installer\Janja-rs-Setup-$version.exe"
