#!/usr/bin/env bash
# Builds the app for macOS (Apple Silicon). Needs Rust and the Xcode command line tools,
# and nasm, meson and pkg-config for FFmpeg.
# Usage: ./build-macos.sh [TARGET FILE]
set -euo pipefail
cd "$(dirname "$0")"
OUT=${1:-Asciiris-macOS-arm64.dmg}
export MACOSX_DEPLOYMENT_TARGET=12.0
T=aarch64-apple-darwin; D=build/macos; A=$D/dmg/Asciiris.app/Contents
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
[ -x build/macos/ffmpeg/ffmpeg ] || packaging/ffmpeg-macos.sh build/macos/ffmpeg
cargo build --release --locked --target $T
rm -rf "$D/dmg" "$D/icon.iconset"
mkdir -p "$A/MacOS" "$A/Resources/licenses" "$D/icon.iconset"
cp "${CARGO_TARGET_DIR:-target}/$T/release/asciiris" "$A/MacOS/"
cp build/macos/ffmpeg/ffmpeg "$A/MacOS/"
cp -R LICENSE THIRD_PARTY.md licenses/* assets/LiberationMono-LICENSE.txt "$A/Resources/licenses/"
python3 packaging/licenses.py $T "$A/Resources/licenses/crates"
for s in 16 32 128 256; do
    sips -z $s $s assets/asciiris.png --out "$D/icon.iconset/icon_${s}x$s.png" > /dev/null
    sips -z $((s * 2)) $((s * 2)) assets/asciiris.png --out "$D/icon.iconset/icon_${s}x$s@2x.png" > /dev/null
done
cp assets/asciiris.png "$D/icon.iconset/icon_512x512.png"
iconutil -c icns -o "$A/Resources/asciiris.icns" "$D/icon.iconset"
sed "s/@VERSION@/$VERSION/" packaging/Info.plist > "$A/Info.plist"
plutil -lint "$A/Info.plist"
# Without a paid Apple account only a local signature is possible, Apple Silicon requires at least that
codesign --force --sign - "$A/MacOS/ffmpeg"
codesign --force --sign - "$D/dmg/Asciiris.app"
codesign --verify --deep --strict "$D/dmg/Asciiris.app"
ln -s /Applications "$D/dmg/Applications"
rm -f "$OUT"
hdiutil create -volname Asciiris -srcfolder "$D/dmg" -format UDZO -ov "$OUT"
hdiutil verify "$OUT"
