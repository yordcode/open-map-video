#!/bin/bash
# Build a Debian package natively, or package a Linux binary from a cross-build.
set -euo pipefail
cd "$(dirname "$0")/.."
export LC_ALL=C
if [[ $# == 0 ]]; then
    cargo build --locked --release
fi
binary=${1:-${CARGO_TARGET_DIR:-target}/release/openmapvideo}
out=${2:-target/packaging/linux}
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml)
case "$(readelf -h "$binary" | awk -F': *' '/Machine:/ {print $2}')" in
    AArch64) arch=arm64 ;;
    'Advanced Micro Devices X86-64') arch=amd64 ;;
    *) echo "Expected an ARM64 or x86-64 Linux executable" >&2; exit 1 ;;
esac
glibc=$(readelf --version-info "$binary" | sed -n 's/.*Name: GLIBC_\([0-9.]*\) .*/\1/p' | sort -V | tail -1)
[[ -n $glibc && -n $version ]]
root=$(mktemp -d)
trap 'rm -r -- "$root"' EXIT
install -Dm755 "$binary" "$root/usr/bin/openmapvideo"
install -Dm644 assets/icons/app.png "$root/usr/share/pixmaps/openmapvideo.png"
install -Dm644 scripts/linux/openmapvideo.desktop "$root/usr/share/applications/openmapvideo.desktop"
install -Dm644 scripts/linux/openmapvideo.xml "$root/usr/share/mime/packages/openmapvideo.xml"
doc="$root/usr/share/doc/openmapvideo"
install -Dm644 LICENSE "$doc/copyright"
install -m644 THIRD_PARTY.md "$doc/"
cp -R docs/licenses "$doc/"
mkdir -p "$root/DEBIAN" "$out"
cat >"$root/DEBIAN/control" <<CONTROL
Package: openmapvideo
Version: $version
Architecture: $arch
Section: video
Priority: optional
Maintainer: Yord <222199628+yordcode@users.noreply.github.com>
Homepage: https://github.com/yordcode/open-map-video
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: libc6 (>= $glibc), libgcc-s1, libasound2t64 | libasound2, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libxi6, libxcursor1, libxrandr2, libxinerama1, libwayland-client0, libvulkan1, mesa-vulkan-drivers | vulkan-icd, ffmpeg, ca-certificates
Recommends: xdg-desktop-portal, xdg-desktop-portal-gtk | xdg-desktop-portal-backend, shared-mime-info
Description: Create animated maps and export videos
 Draw routes and regions, animate map layers and export MP4, WebM or GIF.
 Includes offline maps and regional data for Myanmar and Thailand.
CONTROL
name="Open-Map-Video-Linux-$arch.deb"
dpkg-deb --root-owner-group -Zxz -z4 --build "$root" "$out/$name"
(cd "$out" && sha256sum "$name" > "$name.sha256")
