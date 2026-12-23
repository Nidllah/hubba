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
url="https://github.com/Nidllah/hubba/releases/latest/download/$asset"
# A new release gets its macOS file later than the others: until then, take the newest
# release that has one.
if [ "$asset" = hubba-macos-arm64 ]; then
  url="$(curl -fsSL "https://api.github.com/repos/Nidllah/hubba/releases" \
    | grep -o "https://[^\"]*/$asset" | head -n 1)"
fi
curl -fL "$url" -o "$dir/hubba.tmp"
chmod +x "$dir/hubba.tmp"
mv "$dir/hubba.tmp" "$dir/hubba"

if [ "$(uname -s)" = Linux ]; then
  apps="$HOME/.local/share/applications"
  icons="$HOME/.local/share/icons/hicolor"
  mkdir -p "$apps"
  # The app icon for the menu and the taskbar (best effort: no icon is no reason to fail).
  for size in 32 48 64 128 256 512; do
    mkdir -p "$icons/${size}x${size}/apps"
    curl -fsSL "https://raw.githubusercontent.com/Nidllah/hubba/main/crates/hubba-app/assets/icon-$size.png" \
      -o "$icons/${size}x${size}/apps/hubba.png" || true
  done
  cat > "$apps/hubba.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=hubba
Comment=Your personal hub
Exec=$dir/hubba
Icon=hubba
StartupWMClass=hubba
Terminal=false
Categories=Utility;
DESKTOP
fi
# Check that it actually runs on this system before saying it's installed.
if ! "$dir/hubba" --version >/dev/null 2>&1; then
  echo "hubba was downloaded but can't start on this system:"
  "$dir/hubba" --version || true
  echo "Please report this at https://github.com/Nidllah/hubba/issues"
  exit 1
fi

echo "Installed to $dir/hubba. It updates itself from now on."
echo "Open it from your app menu (search for \"hubba\")."
case ":$PATH:" in
  *":$dir:"*) echo "Or type: hubba" ;;
  *)
    # Most distributions add ~/.local/bin to PATH at login once the folder exists,
    # so after the first install the command works from the next login on.
    echo "To start it from a terminal right now, type: $dir/hubba"
    echo "(After you log out and in again, typing 'hubba' works too.)"
    ;;
esac
