#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# Run with xvfb-run on Linux. Use a disposable home and no Telegram account.
set -euo pipefail

bundle=$(realpath -- "${1:?Pass the extracted release directory}")
sandbox=$(mktemp -d)
trap 'rm -rf -- "$sandbox"' EXIT
export HOME="$sandbox/home with spaces"
export XDG_DATA_HOME="$sandbox/data"
export XDG_CONFIG_HOME="$sandbox/config"
export XDG_CACHE_HOME="$sandbox/cache"
export XDG_RUNTIME_DIR="$sandbox/runtime"
export XDG_SESSION_TYPE=x11
export LIBGL_ALWAYS_SOFTWARE=1
unset WAYLAND_DISPLAY TG_ID TG_HASH RUSTGRAM_PROXY
mkdir -p "$HOME" "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"

bash "$bundle/install-linux.sh"
desktop="$XDG_DATA_HOME/applications/rustgram.desktop"
desktop-file-validate "$desktop"
test -x "$HOME/.local/bin/rustgram"
test -f "$XDG_DATA_HOME/icons/hicolor/scalable/apps/rustgram.svg"
ldd "$HOME/.local/bin/rustgram" > "$sandbox/ldd.txt"
cat "$sandbox/ldd.txt"
if grep -q 'not found' "$sandbox/ldd.txt"; then
    exit 1
fi

# Launch the installed desktop entry through Rofi, not the build directory.
timeout 20s rofi -no-config -show drun -filter RustGram -auto-select
window=$(timeout 25s xdotool search --sync --onlyvisible --limit 1 --name '^RustGram$')
sleep 2
xdotool getwindowname "$window"
echo "RustGram window is visible after launch through rofi."
