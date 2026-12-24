#!/bin/sh

# Przygotowuje kontener Arch Linux do zbudowania AppImage.
# Układ skryptów pochodzi z https://github.com/pkgforge-dev/TEMPLATE-AppImage

set -eu

cd "$(dirname "$0")"

echo "Installing package dependencies..."
echo "---------------------------------------------------------------"
pacman -Syu --noconfirm \
	adwaita-icon-theme \
	glib2-devel        \
	gtk4               \
	hwdata             \
	libadwaita         \
	librsvg            \
	rust               \
	smartmontools

echo "Installing debloated packages..."
echo "---------------------------------------------------------------"
get-debloated-pkgs --add-common --prefer-nano

echo "Building Sprzecior..."
echo "---------------------------------------------------------------"
(
	cd ../..
	cargo build --release --locked
	make install PREFIX=/usr
)

# quick-sharun czyta wersję z tego pliku
sed -n 's/^version = "\(.*\)"/\1/p' ../../Cargo.toml | head -n 1 > ~/version
