#!/bin/sh
# Installs (or reinstalls) the latest hubba on Linux (x64) or macOS (Apple Silicon).
#   curl -fsSL https://raw.githubusercontent.com/Nidllah/hubba/main/install.sh | sh
set -eu
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) asset=hubba-linux-x64 ;;
  Darwin-arm64) asset=hubba-macos-arm64 ;;
  *) echo "No ready-made hubba for $(uname -s) $(uname -m). Build it from source (see README)."; exit 1 ;;
esac
dir="$HOME/.local/bin"
mkdir -p "$dir"
echo "Downloading the latest hubba..."
curl -fL "https://github.com/Nidllah/hubba/releases/latest/download/$asset" -o "$dir/hubba.tmp"
chmod +x "$dir/hubba.tmp"
mv "$dir/hubba.tmp" "$dir/hubba"

if [ "$(uname -s)" = Linux ]; then
  apps="$HOME/.local/share/applications"
  mkdir -p "$apps"
  cat > "$apps/hubba.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=hubba
Comment=Your personal hub
Exec=$dir/hubba
Terminal=false
Categories=Utility;
DESKTOP
fi
echo "Installed to $dir/hubba. It updates itself from now on."
case ":$PATH:" in *":$dir:"*) ;; *) echo "Tip: add $dir to your PATH to run 'hubba' from a terminal." ;; esac
