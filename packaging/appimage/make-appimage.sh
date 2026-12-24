#!/bin/sh

set -eu

cd "$(dirname "$0")"

ID=io.github.Jarogniew13k.Sprzecior
ARCH=$(uname -m)
REPO=${GITHUB_REPOSITORY:-Jarogniew13k/Sprzecior}
export ARCH
export OUTPATH=./dist
export OUTNAME=Sprzecior-"$(cat ~/version)"-anylinux-"$ARCH".AppImage
export ADD_HOOKS="self-updater.hook"
export UPINFO="gh-releases-zsync|${REPO%/*}|${REPO#*/}|latest|*$ARCH.AppImage.zsync"
export ICON=/usr/share/icons/hicolor/scalable/apps/"$ID".svg
export DESKTOP=/usr/share/applications/"$ID".desktop
export GTK_FIX_NONSENSE=1

# Deploy dependencies
quick-sharun \
	/usr/bin/sprzecior \
	/usr/bin/smartctl  \
	/usr/share/hwdata  \
	/usr/share/libdrm

# Turn AppDir into AppImage
quick-sharun --make-appimage

# Test the app for 12 seconds
quick-sharun --test ./dist/*.AppImage

# Okno działa, a czy działa „Odblokuj”? Pomocnik musi się przywitać
# i znaleźć dołączony smartctl, także bez programów z systemu.
echo "Testing the privileged helper..."
echo "---------------------------------------------------------------"
disk=$(ls /sys/block | grep -E '^(sd|nvme|vd)' | head -n 1)
out=$(printf '{"cmd":"smart","disk":"%s"}\n' "$disk" \
	| env -i PATH=/usr/bin HOME="$HOME" APPIMAGE_EXTRACT_AND_RUN=1 \
	  ./dist/"$OUTNAME" --helper)
echo "$out" | cut -c 1-300
echo "$out" | head -n 1 | grep -qx '{"ok":"ready"}'
echo "$out" | grep -q '"smartctl":{'

# Nazwy urządzeń muszą pochodzić z dołączonych baz
APPIMAGE_EXTRACT_AND_RUN=1 ./dist/"$OUTNAME" --report | tail -n 40
