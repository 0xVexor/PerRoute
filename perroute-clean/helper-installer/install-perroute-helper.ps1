$ErrorActionPreference = "Stop"
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$StateDir = Join-Path $env:USERPROFILE ".perroute-browser"
$BinDir = Join-Path $StateDir "bin"
$LocalExtDir = Join-Path $env:LOCALAPPDATA "PerRoute\extension"
New-Item -ItemType Directory -Force -Path $BinDir | Out-Null

$SrcCli = Join-Path $ScriptDir "perroute-cli.exe"
if (-not (Test-Path $SrcCli)) {
  throw "perroute-cli.exe was not found next to install-perroute-helper.ps1. Build on Windows using build-windows-helper.ps1."
}

# Stop running binaries before replacing them on upgrade
Get-Process -Name "perroute-cli" -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq (Join-Path $BinDir "perroute-cli.exe") } | Stop-Process -Force -ErrorAction SilentlyContinue
Get-Process -Name "xray" -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$BinDir*" } | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 300

$DstCli = Join-Path $BinDir "perroute-cli.exe"
Copy-Item -Force $SrcCli $DstCli

$SrcXray = Join-Path $ScriptDir "xray.exe"
$DstXray = Join-Path $BinDir "xray.exe"
if (Test-Path $SrcXray) {
  Copy-Item -Force $SrcXray $DstXray
} elseif (-not (Test-Path $DstXray)) {
  Write-Host "Downloading official Xray-windows-64.zip..."
  $TmpZip = Join-Path $env:TEMP "perroute-xray-win64.zip"
  Invoke-WebRequest -UseBasicParsing -Uri "https://github.com/XTLS/Xray-core/releases/latest/download/Xray-windows-64.zip" -OutFile $TmpZip
  Expand-Archive -Force -Path $TmpZip -DestinationPath $BinDir
  Remove-Item -Force $TmpZip -ErrorAction SilentlyContinue
}

foreach ($dat in @("geoip.dat", "geosite.dat")) {
  $srcDat = Join-Path $ScriptDir $dat
  if (Test-Path $srcDat) {
    Copy-Item -Force $srcDat (Join-Path $BinDir $dat)
  }
}

# Copy browser extension to a permanent user-writable folder (0 Admin needed)
$SrcExt = Join-Path $ScriptDir "extension"
if (Test-Path $SrcExt) {
  if (Test-Path $LocalExtDir) { Remove-Item -Recurse -Force $LocalExtDir }
  New-Item -ItemType Directory -Force -Path (Split-Path -Parent $LocalExtDir) | Out-Null
  Copy-Item -Recurse -Force $SrcExt $LocalExtDir
  try { Set-Clipboard -Value $LocalExtDir } catch { }
}

Write-Host "Registering Chrome, Edge, Brave & Firefox Native Messaging (HKCU - zero Admin)..."
& $DstCli install-browser-host

$DaemonArgs = @("browser-daemon")
if (Test-Path $DstXray) {
  $DaemonArgs += @("--core", $DstXray)
}

# Zero-admin Login Startup (silent HKCU Run via VBScript, zero console flash)
$VbsPath = Join-Path $BinDir "launch-helper.vbs"
$CmdQuoted = '""' + $DstCli + '"" browser-daemon'
if (Test-Path $DstXray) {
  $CmdQuoted += ' --core ""' + $DstXray + '""'
}
$VbsBody = "CreateObject(""WScript.Shell"").Run ""$CmdQuoted"", 0, False`r`n"
Set-Content -Path $VbsPath -Value $VbsBody -Encoding ASCII
$RunKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
if (-not (Test-Path $RunKey)) { New-Item -Path $RunKey -Force | Out-Null }
Set-ItemProperty -Path $RunKey -Name "PerRouteHelper" -Value ('wscript.exe "' + $VbsPath + '"')

Start-Process -FilePath $DstCli -ArgumentList $DaemonArgs -WindowStyle Hidden

$GuideHtml = Join-Path $ScriptDir "setup-guide.html"
if ((Test-Path $GuideHtml) -and (Test-Path $LocalExtDir)) {
  $Encoded = [Uri]::EscapeDataString($LocalExtDir)
  $GuideUri = ([Uri]$GuideHtml).AbsoluteUri + "?os=win&extPath=" + $Encoded
  Start-Process $GuideUri
}

Write-Host ""
Write-Host "PerRoute Helper installed & running (no Admin needed)!" -ForegroundColor Green
if (Test-Path $LocalExtDir) {
  Write-Host "Extension path copied to clipboard: $LocalExtDir" -ForegroundColor Cyan
  Write-Host "In Chrome open chrome://extensions -> Developer mode -> Load unpacked -> Ctrl+V -> Enter"
}
