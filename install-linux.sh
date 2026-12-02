#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
set -euo pipefail

root=$(cd -- "$(dirname -- "$0")" && pwd)
if [[ $(uname -s) != Linux || $EUID -eq 0 ]]; then
    echo "Run this installer as your regular Linux desktop user." >&2
    exit 1
fi

if [[ $# -eq 2 && $1 == --binary ]]; then
    source_binary=$2
elif [[ $# -ne 0 ]]; then
    echo "Usage: bash install-linux.sh [--binary /path/to/rustgram]" >&2
    exit 2
elif [[ -f "$root/Cargo.toml" ]]; then
    cd -- "$root"
    cargo +stable build --release --locked --target-dir "$root/target"
    source_binary="$root/target/release/rustgram"
else
    source_binary="$root/rustgram"
fi

if [[ ! -f "$source_binary" || ! -x "$source_binary" ]]; then
    echo "Missing executable: $source_binary" >&2
    exit 1
fi

data_dir="${XDG_DATA_HOME:-$HOME/.local/share}"
[[ $data_dir == /* ]] || data_dir="$HOME/.local/share"
binary="$HOME/.local/bin/rustgram"
desktop="$data_dir/applications/rustgram.desktop"
icon="$data_dir/icons/hicolor/scalable/apps/rustgram.svg"
tick=$(printf '\140')

# Exec is a desktop-entry command line, not a shell command. Quoting
# supports spaces; refuse unusual paths that would need two escape layers.
case "$binary" in
    *'%'*|*'\'*|*'"'*|*'$'*|*"$tick"*|*$'\n'*|*$'\r'*|*$'\t'*)
        echo "Unsupported character in the executable path: $binary" >&2
        exit 1 ;;
esac
[[ $binary == /* ]] || { echo "HOME must be absolute" >&2; exit 1; }

mkdir -p -- "$(dirname -- "$binary")" "$(dirname -- "$desktop")" "$(dirname -- "$icon")"
tmp=""
trap 'if [[ -n "$tmp" ]]; then rm -f -- "$tmp"; fi' EXIT

# Replace the executable atomically so an already running process can exit
# normally. Do not copy or modify account, proxy or API credential files.
put_file() {
    local mode=$1 source=$2 dest=$3
    tmp=$(mktemp "$dest.tmp.XXXXXX")
    install -m "$mode" -- "$source" "$tmp"
    mv -fT -- "$tmp" "$dest"
    tmp=""
}

put_file 0644 "$root/packaging/linux/rustgram.svg" "$icon"
put_file 0755 "$source_binary" "$binary"

tmp=$(mktemp --suffix=.desktop "$desktop.tmp.XXXXXX")
while IFS= read -r line; do
    if [[ $line == Exec=rustgram ]]; then
        printf 'Exec="%s"\n' "$binary"
    else
        printf '%s\n' "$line"
    fi
done < "$root/packaging/linux/rustgram.desktop" > "$tmp"
chmod 0644 "$tmp"
if command -v desktop-file-validate >/dev/null 2>&1; then
    desktop-file-validate "$tmp"
fi
mv -fT -- "$tmp" "$desktop"
tmp=""

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$data_dir/applications" || true
fi
printf 'Installed: %s\nDesktop entry: %s\nOpen with: rofi -show drun (search RustGram)\n' "$binary" "$desktop"
