#!/bin/bash
# Rebuild from the release's ffmpeg-sources archives on Apple Silicon.
set -euo pipefail
arch=${1:?Expected macos-arm64, windows-arm64 or windows-x64}
src=$(cd "${2:?Expected source archive directory}" && pwd)
root=$(mktemp -d /tmp/omv-encoder.XXXXXXXX)
echo "Working directory: $root"
cd "$root"
jobs=${JOBS:-6}
prefix=$root/prefix
tools=$root/build-tools
case "$arch" in
  windows-x64) triplet=x86_64-w64-mingw32; cpu=x86_64; vpx=generic-gnu ;;
  windows-arm64) triplet=aarch64-w64-mingw32; cpu=aarch64; vpx=arm64-win64-gcc ;;
  macos-arm64) triplet=; vpx=arm64-darwin25-gcc; tools=$prefix ;;
  *) echo "Unknown architecture: $arch" >&2; exit 2 ;;
esac
for archive in pkgconf.tar.xz libvpx.tar.gz opus.tar.gz ffmpeg.tar.xz; do
  tar xf "$src/$archive"
done
(cd pkgconf-* && ./configure --prefix="$tools" && make -j"$jobs" && make install)
opus=()
ff=(--enable-videotoolbox)
if [[ -n "$triplet" ]]; then
  export PATH="${OMV_CROSS_COMPILER:?Set to the LLVM-MinGW bin directory}:$PATH"
  export CC=$triplet-clang CXX=$triplet-clang++ AR=$triplet-ar RANLIB=$triplet-ranlib
  export CROSS=$triplet- LD=$CC STRIP=$triplet-strip AS=$CC
  opus=(--host="$triplet" --disable-rtcd)
  ff=(--enable-cross-compile --cross-prefix="$CROSS" --arch="$cpu" --target-os=mingw32 --enable-mediafoundation --extra-libs=-l:libwinpthread.a)
  if [[ "$cpu" = x86_64 ]]; then ff+=(--disable-x86asm); fi
fi
(cd libvpx-* && ./configure --target="$vpx" --prefix="$prefix" --disable-examples --disable-tools --disable-docs --disable-unit-tests && make -j"$jobs" && make install)
(cd opus-* && ./configure --prefix="$prefix" --disable-shared --disable-doc --disable-extra-programs ${opus[@]+"${opus[@]}"} && make -j"$jobs" && make install)
if [[ -f "$prefix/lib/libopus.lib" && ! -e "$prefix/lib/libopus.a" ]]; then
  ln "$prefix/lib/libopus.lib" "$prefix/lib/libopus.a"
fi
cd ffmpeg-*
PKG_CONFIG_LIBDIR="$prefix/lib/pkgconfig" ./configure --prefix="$prefix" "${ff[@]}" \
  --disable-autodetect --disable-doc --disable-debug --disable-ffplay --enable-libvpx --enable-libopus \
  --pkg-config="$tools/bin/pkgconf" --extra-cflags="-I$prefix/include" --extra-ldflags="-L$prefix/lib"
make -j"$jobs"
make install
echo "Encoder directory: $prefix/bin"
