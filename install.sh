#!/bin/sh
set -e

REPO="https://github.com/jmmanzano/alquife"
INSTALL_DIR="/usr/local/bin"

echo "Alquife installer"
echo "===================="

# Detect architecture
ARCH=$(uname -m)
case "$ARCH" in
    x86_64) ASSET="alquife-linux-x86_64" ;;
    *)
        echo "No precompiled binary for $ARCH. Please build from source."
        echo "See: $REPO#build-from-source"
        exit 1
        ;;
esac

# Detect package manager and install runtime dependencies
if command -v pacman >/dev/null 2>&1; then
    echo "Detected Arch Linux"
    sudo pacman -S --needed --noconfirm ffmpeg pipewire wireplumber dbus
elif command -v dnf >/dev/null 2>&1; then
    echo "Detected Fedora"
    sudo dnf install -y ffmpeg pipewire wireplumber dbus
elif command -v apt >/dev/null 2>&1; then
    echo "Detected Debian/Ubuntu"
    sudo apt update
    sudo apt install -y ffmpeg pipewire wireplumber libdbus-1-3
else
    echo "Unknown package manager. Please install manually: ffmpeg, pipewire, wireplumber, dbus"
    echo "Then re-run this script."
    exit 1
fi

# Download latest release binary
echo "Downloading alquife..."
LATEST=$(curl -fsSI "$REPO/releases/latest" | grep -i '^location:' | sed 's/.*tag\///' | tr -d '\r')
if [ -z "$LATEST" ]; then
    echo "Could not find the latest release. See: $REPO/releases" >&2
    exit 1
fi
TMPFILE=$(mktemp)
trap 'rm -f "$TMPFILE"' EXIT
if ! curl -fsSL "$REPO/releases/download/$LATEST/$ASSET" -o "$TMPFILE"; then
    echo "Could not download alquife $LATEST. See: $REPO/releases" >&2
    exit 1
fi
chmod +x "$TMPFILE"

# Install
sudo mv "$TMPFILE" "$INSTALL_DIR/alquife"

echo ""
echo "Alquife $LATEST installed to $INSTALL_DIR/alquife"
echo "Run 'alquife' for the terminal interface, or 'alquife gui' for the window."
