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
