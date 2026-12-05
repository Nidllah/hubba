# Installs (or reinstalls) the latest hubba on Windows.
# Run in PowerShell:
#   irm https://raw.githubusercontent.com/Nidllah/hubba/main/install.ps1 | iex
$ErrorActionPreference = 'Stop'
$dir = Join-Path $env:LOCALAPPDATA 'Programs\hubba'
$exe = Join-Path $dir 'hubba.exe'
New-Item -ItemType Directory -Force -Path $dir | Out-Null

Write-Host 'Downloading the latest hubba...'
$url = 'https://github.com/Nidllah/hubba/releases/latest/download/hubba-windows-x64.exe'
Get-Process hubba -ErrorAction SilentlyContinue | Stop-Process -Force
Invoke-WebRequest -Uri $url -OutFile $exe -UseBasicParsing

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
