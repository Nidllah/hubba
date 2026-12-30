# Installs (or reinstalls) the latest hubba on Windows.
# Run in PowerShell:
#   irm https://raw.githubusercontent.com/Nidllah/hubba/main/install.ps1 | iex
$ErrorActionPreference = 'Stop'
$dir = Join-Path $env:LOCALAPPDATA 'Programs\hubba'
$exe = Join-Path $dir 'hubba.exe'
New-Item -ItemType Directory -Force -Path $dir | Out-Null

Write-Host 'Downloading the latest hubba...'
$release = Invoke-RestMethod -Uri 'https://api.github.com/repos/Nidllah/hubba/releases/latest' -UseBasicParsing
$file = $release.assets | Where-Object { $_.name -eq 'hubba-windows-x64.exe' }
if (-not $file -or $file.digest -notlike 'sha256:*') {
    throw "Couldn't ask GitHub about the latest hubba. Try again in a while, or see https://github.com/Nidllah/hubba/releases"
}
# Beside the old one until it's known to be the right file.
$new = Join-Path $dir 'hubba.download'
Invoke-WebRequest -Uri $file.browser_download_url -OutFile $new -UseBasicParsing
if ("sha256:$((Get-FileHash -Path $new -Algorithm SHA256).Hash)" -ne $file.digest) {
    Remove-Item $new
    throw "The download isn't the file GitHub has, so it was not installed. Try again."
}
Get-Process hubba -ErrorAction SilentlyContinue | Stop-Process -Force
Get-Process hubba -ErrorAction SilentlyContinue | Wait-Process -Timeout 10 -ErrorAction SilentlyContinue
Move-Item -Force $new $exe

# Start menu shortcut so it can be found with the Windows key.
$lnk = Join-Path ([Environment]::GetFolderPath('Programs')) 'hubba.lnk'
$shell = New-Object -ComObject WScript.Shell
$s = $shell.CreateShortcut($lnk)
$s.TargetPath = $exe
$s.WorkingDirectory = $dir
$s.Save()

Write-Host "Installed to $exe"
Write-Host 'Find "hubba" in the Start menu. It updates itself from now on.'
Start-Process $exe
