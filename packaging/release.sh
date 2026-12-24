#!/bin/sh

# Publikuje wydanie z plikami z ./dist. Uruchamiane przez GitHub Actions.

set -eu

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
tag=v$version

if [ "${GITHUB_REF_TYPE-}" = tag ] && [ "$GITHUB_REF_NAME" != "$tag" ]; then
	>&2 echo "Tag $GITHUB_REF_NAME nie pasuje do wersji $version z Cargo.toml"
	exit 1
fi

if [ "$(gh release view "$tag" --json assets --jq '.assets | length' \
  2>/dev/null || echo 0)" -gt 0 ]; then
	>&2 echo "Wydanie $tag już istnieje. Podnieś wersję w Cargo.toml."
	exit 1
elif gh release view "$tag" >/dev/null 2>&1; then
	# Wydanie założone ręcznie na stronie GitHuba, brakuje mu tylko plików
	gh release upload "$tag" dist/*.AppImage dist/*.AppImage.zsync
else
	gh release create "$tag" \
		--target "$GITHUB_SHA" \
		--latest \
		--title "Sprzęcior $version" \
		--notes-file packaging/RELEASE_NOTES.md \
		dist/*.AppImage dist/*.AppImage.zsync
fi
