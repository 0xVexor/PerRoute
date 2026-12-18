$ErrorActionPreference = "Stop"
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$CleanRoot = Split-Path -Parent $ScriptDir
$OutDir = Join-Path $CleanRoot "dist\PerRoute-Helper-Windows"
$OutZip = Join-Path $CleanRoot "dist\PerRoute-Helper-Windows.zip"

node (Join-Path $CleanRoot "browser-extension\scripts\build.mjs")
cargo build --release --manifest-path (Join-Path $CleanRoot "Cargo.toml") -p perroute-cli

Remove-Item -Recurse -Force $OutDir -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

Copy-Item (Join-Path $CleanRoot "target\release\perroute-cli.exe") (Join-Path $OutDir "perroute-cli.exe")
Copy-Item (Join-Path $ScriptDir "PerRoute-Helper-Windows.bat") (Join-Path $OutDir "PerRoute-Helper-Windows.bat")
Copy-Item (Join-Path $ScriptDir "install-perroute-helper.ps1") (Join-Path $OutDir "install-perroute-helper.ps1")
Copy-Item (Join-Path $ScriptDir "setup-guide.html") (Join-Path $OutDir "setup-guide.html")
Copy-Item -Recurse (Join-Path $CleanRoot "browser-extension\dist\chrome") (Join-Path $OutDir "extension")

$RepoRoot = Split-Path -Parent $CleanRoot
$WinXrayDir = Join-Path $RepoRoot "tools\xray\windows-amd64"
if (Test-Path (Join-Path $WinXrayDir "xray.exe")) {
  Copy-Item (Join-Path $WinXrayDir "xray.exe") (Join-Path $OutDir "xray.exe")
}
foreach ($dat in @("geoip.dat", "geosite.dat")) {
  $src = Join-Path $RepoRoot "tools\xray\macos-arm64\$dat"
  if (Test-Path $src) { Copy-Item $src (Join-Path $OutDir $dat) }
}

if (Test-Path $OutZip) { Remove-Item -Force $OutZip }
Compress-Archive -Path "$OutDir\*" -DestinationPath $OutZip
Write-Host "Built complete Windows Zero-Admin setup package -> $OutZip"
