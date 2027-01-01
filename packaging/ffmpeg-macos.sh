#!/usr/bin/env bash
# Builds a small FFmpeg for macOS (Apple Silicon) from the official sources. Usage: ffmpeg-macos.sh FOLDER
# It has no network support, the app does not need it.
set -euo pipefail
OUT=$1; mkdir -p "$OUT"; cd "$OUT"; P=$PWD/prefix
export MACOSX_DEPLOYMENT_TARGET=12.0 PKG_CONFIG_LIBDIR=$P/lib/pkgconfig
X264=b35605ace3ddf7c1a5d67a2eb553f034aef41d55

fetch() { # name, URL, SHA-256
    [ -f "$1" ] || curl -fL --retry 3 -o "$1" "$2"
    echo "$3  $1" | shasum -a 256 -c -
    tar xf "$1"
}
fetch ffmpeg-9.0.2.tar.xz https://ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz \
    8c3850283eb25fa026482078a04051e0be17347b09ef81a0849bec15a96e002e
fetch dav1d-1.6.0.tar.xz https://downloads.videolan.org/pub/videolan/dav1d/1.6.0/dav1d-1.6.0.tar.xz \
    bf6e056c1260cd0de03bacc41a49c738809750c7c3544ec2629070dc512562b7
fetch x264-$X264.tar.gz https://code.videolan.org/videolan/x264/-/archive/$X264/x264-$X264.tar.gz \
    cd71a7515b0e9a012e1ac9b1f8415bebcaf6fc97d4db32286642ac4c0fbe24f9
N=$(sysctl -n hw.ncpu)
(cd x264-$X264 && ./configure --prefix="$P" --enable-static --enable-pic --disable-cli --disable-opencl \
    && make -j"$N" && make install)
(cd dav1d-1.6.0 && meson setup build --prefix="$P" --libdir=lib --default-library=static --buildtype=release \
    -Denable_tools=false -Denable_tests=false && ninja -C build install)
(cd ffmpeg-9.0.2 && ./configure --prefix="$P" --pkg-config-flags=--static --enable-gpl --enable-version3 \
    --disable-autodetect --disable-network --disable-doc --disable-ffplay --disable-ffprobe --disable-debug \
    --enable-zlib --enable-bzlib --enable-avfoundation --enable-videotoolbox --enable-audiotoolbox \
    --enable-libx264 --enable-libdav1d && make -j"$N" && make install)
cp "$P/bin/ffmpeg" ffmpeg
# Only libraries that are part of macOS
if otool -L ffmpeg | tail -n +2 | grep -vE '^\s*(/usr/lib/|/System/Library/)'; then exit 1; fi
