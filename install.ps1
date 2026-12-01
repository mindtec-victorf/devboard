$ErrorActionPreference = "Stop"
function Pick($value, $default) { if ($value) { $value } else { $default } }
$Repo = Pick $env:DEVBOARD_REPO "https://github.com/mindtec-victorf/devboard"
$App  = Pick $env:DEVBOARD_APP  (Join-Path $env:LOCALAPPDATA "devboard\app")
$Bin  = Pick $env:DEVBOARD_BIN  (Join-Path $env:LOCALAPPDATA "devboard\bin")
$Releases = Pick $env:DEVBOARD_RELEASES "https://github.com/mindtec-victorf/devboard/releases/download"

New-Item -ItemType Directory -Force -Path (Split-Path $App) | Out-Null
if ($env:DEVBOARD_SRC) {
  if (Test-Path $App) { Remove-Item -Recurse -Force $App }
  New-Item -ItemType Junction -Path $App -Target $env:DEVBOARD_SRC | Out-Null
} elseif (Test-Path (Join-Path $App ".git")) {
  git -C $App pull --ff-only -q
} elseif (Get-Command git -ErrorAction SilentlyContinue) {
  git clone -q --depth 1 $Repo $App
} else {
  $zip = Join-Path $env:TEMP "devboard-main.zip"
  Invoke-WebRequest "$Repo/archive/refs/heads/main.zip" -OutFile $zip -UseBasicParsing
  $tmp = Join-Path $env:TEMP "devboard-main"
  if (Test-Path $tmp) { Remove-Item -Recurse -Force $tmp }
  Expand-Archive $zip -DestinationPath $tmp
  if (Test-Path $App) { Remove-Item -Recurse -Force $App }
  Move-Item (Join-Path $tmp "devboard-main") $App
}

New-Item -ItemType Directory -Force -Path $Bin | Out-Null
$launcher = Get-Content (Join-Path $App "scripts\devboard")
$version = (($launcher | Where-Object { $_ -like "VERSION=*" }) -replace "^VERSION=", "").Trim()
$exe = Join-Path $Bin "devboard.exe"
if ($env:DEVBOARD_BINARY) {
  Copy-Item $env:DEVBOARD_BINARY $exe -Force
} else {
  $want = (($launcher | Where-Object { $_ -like "SHA256_x86_64_pc_windows_msvc=*" }) -replace "^SHA256_x86_64_pc_windows_msvc=", "").Trim()
  if (-not $want) { throw "devboard: this version has no Windows checksum yet; set DEVBOARD_BINARY to a devboard.exe" }
  $part = "$exe.part"
  $asset = "devboard-$version-x86_64-pc-windows-msvc.exe"
  try {
    Invoke-WebRequest "$Releases/v$version/$asset" -OutFile $part -UseBasicParsing
  } catch {
    if (-not (Get-Command gh -ErrorAction SilentlyContinue)) { throw "devboard: could not download $asset (a private repository needs the GitHub CLI, gh, logged in)" }
    $dl = "$exe.download"
    if (Test-Path $dl) { Remove-Item -Recurse -Force $dl }
    gh release download "v$version" -R mindtec-victorf/devboard -p $asset -D $dl
    if ($LASTEXITCODE -ne 0) { throw "devboard: could not download $asset" }
    Move-Item (Join-Path $dl $asset) $part -Force
    Remove-Item -Recurse -Force $dl
  }
  if ((Get-FileHash $part -Algorithm SHA256).Hash.ToLower() -ne $want.ToLower()) {
    Remove-Item $part
    throw "devboard: the downloaded binary does not match its checksum; nothing was installed"
  }
  Move-Item $part $exe -Force
}
$shim = Join-Path $Bin "devboard.cmd"
Set-Content -Path $shim -Encoding oem -Value @("@echo off", "`"$exe`" %*")
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if (-not (($userPath -split ";") -contains $Bin)) {
  [Environment]::SetEnvironmentVariable("Path", (($userPath, $Bin) | Where-Object { $_ }) -join ";", "User")
  Write-Host "devboard: added $Bin to your user PATH (open a new terminal)"
}
$env:Path = "$Bin;$env:Path"
Write-Host "devboard: CLI at $exe ($(& $exe version))"

foreach ($agentHome in @((Join-Path $HOME ".codex"), (Join-Path $HOME ".copilot"))) {
  if (-not (Test-Path $agentHome)) { continue }
  $skills = Join-Path $agentHome "skills"
  New-Item -ItemType Directory -Force -Path $skills | Out-Null
  $link = Join-Path $skills "devboard"
  if (Test-Path $link) { Remove-Item -Recurse -Force $link }
  New-Item -ItemType Junction -Path $link -Target (Join-Path $App "skills\devboard") | Out-Null
  Write-Host "devboard: skill linked into $link"
}
if (Test-Path (Join-Path $HOME ".codex"))  { & $exe setup-agent codex }
if (Test-Path (Join-Path $HOME ".gemini")) { & $exe setup-agent gemini }
Write-Host "devboard: done. Per project: 'devboard setup-agent cursor|copilot|agents', then 'devboard init <id> --title ... --repo .'"
