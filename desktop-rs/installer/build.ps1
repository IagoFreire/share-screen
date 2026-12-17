# Builds the release app and its installer: target\installer\Janja-rs-Setup-<version>.exe.
# Upload it, with latest.yml, to a GitHub release: copies of this app update to it,
# and so do Electron Janja installs (latest.yml is their feed).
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
$name = "Janja-rs-Setup-$version.exe"
$installer = "$root\target\installer\$name"

# latest.yml, what the Electron Janja's updater reads: publishing it with the installer
# moves those installs over to this app (the installer replaces the Electron one).
$bytes = [IO.File]::ReadAllBytes($installer)
$sha512 = [Convert]::ToBase64String([Security.Cryptography.SHA512]::Create().ComputeHash($bytes))
$date = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ss.fffZ")
$yml = @"
version: $version
files:
  - url: $name
    sha512: $sha512
    size: $($bytes.Length)
path: $name
sha512: $sha512
releaseDate: '$date'
"@
[IO.File]::WriteAllText("$root\target\installer\latest.yml", $yml.Replace("`r`n", "`n") + "`n")

Write-Host "Installer: $installer"
Write-Host "Electron feed: $root\target\installer\latest.yml"
