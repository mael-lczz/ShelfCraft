#!/bin/bash
# Fabrique ShelfCraft-<version>.dmg et .zip (Apple Silicon), sans chemins personnels dans l'exécutable.
#
#   SHELFCRAFT_DIST             dossier de sortie, `dist` par défaut (son ShelfCraft.app est remplacé)
#   SHELFCRAFT_SIGN_IDENTITY    « Developer ID Application: … » ; sans elle, signature locale
#   SHELFCRAFT_NOTARY_PROFILE   profil de `xcrun notarytool store-credentials` ; active la notarisation
set -euo pipefail
cd "$(dirname "$0")/../.."

export SHELFCRAFT_DIST="${SHELFCRAFT_DIST:-$PWD/dist}"
mkdir -p "$SHELFCRAFT_DIST"
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=~ --remap-path-prefix=$PWD=."
export CFLAGS="${CFLAGS:-} -ffile-prefix-map=$HOME=~"
export MACOSX_DEPLOYMENT_TARGET=11.0
cargo xtask bundle

app="$SHELFCRAFT_DIST/ShelfCraft.app"
res="$app/Contents/Resources"
version=$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$app/Contents/Info.plist")
identity="${SHELFCRAFT_SIGN_IDENTITY:--}"
profile="${SHELFCRAFT_NOTARY_PROFILE:-}"
if [ -n "$profile" ] && [ "$identity" = "-" ]; then
    echo "erreur : la notarisation demande SHELFCRAFT_SIGN_IDENTITY" >&2
    exit 1
fi
mkdir -p "$res/licences"
cp LICENSE NOTICE.md assets/fonts/OFL-Inter.txt assets/icons/LICENSE-lucide.txt licenses/* "$res/licences/"
python3 -I packaging/macos/licences.py "$res/licences/dependances-rust.txt"

# Symboles et tables de débogage : ils gardent les chemins des fichiers objets.
strip -Sx "$app/Contents/MacOS/ShelfCraft"
if grep -raqF "$HOME" "$app" || grep -raqF "$USER" "$app"; then
    echo "erreur : chemin personnel dans $app" >&2
    exit 1
fi
if [ "$identity" = "-" ]; then
    codesign --force --deep -s - "$app"
else
    codesign --force --options runtime --timestamp -s "$identity" "$app"
fi
codesign --verify --deep --strict "$app"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
if [ -n "$profile" ]; then
    ditto -c -k --keepParent "$app" "$work/app.zip"
    xcrun notarytool submit "$work/app.zip" --keychain-profile "$profile" --wait
    xcrun stapler staple "$app"
fi

zip="$SHELFCRAFT_DIST/ShelfCraft-$version.zip"
rm -f "$zip"
ditto -c -k --norsrc --noextattr --keepParent "$app" "$zip"

# Image disque : l'app à glisser sur le dossier Applications.
dmg="$SHELFCRAFT_DIST/ShelfCraft-$version.dmg"
mkdir "$work/image"
ditto --norsrc --noextattr "$app" "$work/image/ShelfCraft.app"
ln -s /Applications "$work/image/Applications"
rm -f "$dmg"
hdiutil create -quiet -volname "ShelfCraft $version" -srcfolder "$work/image" -fs HFS+ -format UDZO "$dmg"
if [ "$identity" != "-" ]; then
    codesign --timestamp -s "$identity" "$dmg"
fi
if [ -n "$profile" ]; then
    xcrun notarytool submit "$dmg" --keychain-profile "$profile" --wait
    xcrun stapler staple "$dmg"
fi
hdiutil verify -quiet "$dmg"
(cd "$SHELFCRAFT_DIST" && shasum -a 256 "ShelfCraft-$version.dmg" "ShelfCraft-$version.zip")
