#!/bin/bash
# Fabrique dist/ShelfCraft-<version>.zip (Apple Silicon), sans chemins personnels dans l'exécutable.
set -euo pipefail
cd "$(dirname "$0")/../.."

export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=~ --remap-path-prefix=$PWD=."
export CFLAGS="${CFLAGS:-} -ffile-prefix-map=$HOME=~"
export MACOSX_DEPLOYMENT_TARGET=11.0
cargo xtask bundle

app=dist/ShelfCraft.app
res="$app/Contents/Resources"
version=$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$app/Contents/Info.plist")
mkdir -p "$res/licences"
cp LICENSE NOTICE.md assets/fonts/OFL-Inter.txt assets/icons/LICENSE-lucide.txt licenses/* "$res/licences/"
python3 -I packaging/macos/licences.py "$res/licences/dependances-rust.txt"

# Symboles et tables de débogage : ils gardent les chemins des fichiers objets.
strip -Sx "$app/Contents/MacOS/ShelfCraft"
if grep -raqF "$HOME" "$app" || grep -raqF "$USER" "$app"; then
    echo "erreur : chemin personnel dans $app" >&2
    exit 1
fi
codesign --force --deep -s - "$app"
codesign --verify --deep --strict "$app"

zip="dist/ShelfCraft-$version.zip"
rm -f "$zip"
ditto -c -k --norsrc --noextattr --keepParent "$app" "$zip"
shasum -a 256 "$zip"
