$ErrorActionPreference = "Stop"
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$CleanRoot = Split-Path -Parent (Split-Path -Parent $ScriptDir)
$RepoRoot = Split-Path -Parent $CleanRoot
$OutDir = Join-Path $CleanRoot "dist\Egress-Desktop-Windows"
$OutZip = Join-Path $CleanRoot "dist\Egress-Desktop-Windows.zip"

cargo build --release --manifest-path (Join-Path $CleanRoot "Cargo.toml") -p perroute-cli

$Csc64 = Join-Path $env:WINDIR "Microsoft.NET\Framework64\v4.0.30319\csc.exe"
$Csc32 = Join-Path $env:WINDIR "Microsoft.NET\Framework\v4.0.30319\csc.exe"
$Csc = if (Test-Path $Csc64) { $Csc64 } elseif (Test-Path $Csc32) { $Csc32 } else { throw "csc.exe (.NET Framework 4.x) not found." }

Remove-Item -Recurse -Force $OutDir -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

# Convert icon-128.png -> PerRoute.ico (PNG-encoded single-entry Windows icon)
$IconPng = Join-Path $CleanRoot "browser-extension\src\icons\icon-128.png"
$IcoPath = Join-Path $env:TEMP "perroute-desktop.ico"
if (Test-Path $IconPng) {
  $pngBytes = [IO.File]::ReadAllBytes($IconPng)
  $ms = New-Object IO.MemoryStream
  $bw = New-Object IO.BinaryWriter($ms)
  $bw.Write([UInt16]0); $bw.Write([UInt16]1); $bw.Write([UInt16]1)
  $bw.Write([Byte]128); $bw.Write([Byte]128); $bw.Write([Byte]0); $bw.Write([Byte]0)
  $bw.Write([UInt16]1); $bw.Write([UInt16]32)
  $bw.Write([UInt32]$pngBytes.Length); $bw.Write([UInt32]22)
  $bw.Write($pngBytes); $bw.Flush()
  [IO.File]::WriteAllBytes($IcoPath, $ms.ToArray())
  $bw.Dispose(); $ms.Dispose()
}

$CscArgs = @("/nologo", "/optimize+", "/target:winexe", "/out:" + (Join-Path $OutDir "Egress.exe"), "/r:System.Drawing.dll", "/r:System.Windows.Forms.dll")
if (Test-Path $IcoPath) { $CscArgs += "/win32icon:" + $IcoPath }
$CscArgs += (Join-Path $ScriptDir "PerRouteApp.cs")
& $Csc @CscArgs

Copy-Item (Join-Path $CleanRoot "target\release\perroute-cli.exe") (Join-Path $OutDir "perroute-cli.exe")

$WinXrayDir = Join-Path $RepoRoot "tools\xray\windows-amd64"
if (Test-Path (Join-Path $WinXrayDir "xray.exe")) {
  Copy-Item (Join-Path $WinXrayDir "xray.exe") (Join-Path $OutDir "xray.exe")
}
if (Test-Path (Join-Path $WinXrayDir "wintun.dll")) {
  Copy-Item (Join-Path $WinXrayDir "wintun.dll") (Join-Path $OutDir "wintun.dll")
}
$WinSb = Join-Path $RepoRoot "tools\sing-box\sing-box.exe"
if (Test-Path $WinSb) {
  Copy-Item $WinSb (Join-Path $OutDir "sing-box.exe")
}
foreach ($dat in @("geoip.dat", "geosite.dat")) {
  $src = Join-Path $RepoRoot "tools\xray\macos-arm64\$dat"
  if (Test-Path $src) { Copy-Item $src (Join-Path $OutDir $dat) }
}

if (Test-Path $OutZip) { Remove-Item -Force $OutZip }
Compress-Archive -Path "$OutDir\*" -DestinationPath $OutZip
Write-Host "Built Windows Zero-Admin Desktop App -> $OutZip"
