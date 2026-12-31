#!/bin/bash
# Run from the Linux desktop, beside the release package and its SHA-256 file.
set -euo pipefail
cd "$(dirname "$0")"
arch=$(dpkg --print-architecture)
case "$arch" in arm64|amd64) ;; *) echo "Unsupported architecture: $arch"; exit 1;; esac
deb="Open-Map-Video-Linux-$arch.deb"
if (( EUID == 0 )); then
    echo "Run bash test-linux.sh as your desktop user. The script uses sudo for package changes."
    exit 1
fi
log="test-$arch.log"
if ! touch -- "$log"; then
    log=$(mktemp "/tmp/omv-test-$arch.XXXXXXXX.log")
    echo "Writing test output to $log."
fi
exec > >(tee "$log") 2>&1
echo "Testing Open Map Video on $arch, session ${XDG_SESSION_TYPE:-unknown}"
date -u
if [[ -z ${DISPLAY:-} && -z ${WAYLAND_DISPLAY:-} ]]; then
    echo "Run in a desktop terminal."
    exit 1
fi
if [[ ! -r $deb || ! -r $deb.sha256 ]]; then
    echo "Missing $deb or its checksum in $PWD."
    echo "Run the copy of test-linux.sh beside the package and checksum."
    exit 1
fi
tmp=$(mktemp -d)
trap 'rm -r -- "$tmp"' EXIT
cp -- "$deb" "$deb.sha256" "$tmp/"
cd "$tmp"
[[ $(sha256sum "$deb") == "$(cat "$deb.sha256")" ]] || { echo "Checksum mismatch"; exit 1; }
[[ $(dpkg-deb -f "$deb" Package) == openmapvideo ]]
[[ $(dpkg-deb -f "$deb" Architecture) == "$arch" ]]
if pgrep -r RSDTt -x openmapvideo >/dev/null; then
    echo "Save your work and close Open Map Video to continue."
    while pgrep -r RSDTt -x openmapvideo >/dev/null; do sleep 2; done
fi
if [[ $(dpkg-query -W -f='${db:Status-Status}' openmapvideo 2>/dev/null || true) == installed ]]; then
    sudo dpkg --remove openmapvideo
fi
cache=${XDG_CACHE_HOME:-"$HOME/.cache"}
[[ $cache == /* && $cache != / ]]
if [[ -d $cache/openmapvideo ]]; then
    echo "Clearing Open Map Video cache"
    find "$cache/openmapvideo" -xdev -depth -delete
fi
sudo apt-get install -y --no-remove "./$deb"
dpkg-query -W openmapvideo
dpkg --verify openmapvideo
/usr/bin/ffmpeg -version | sed -n '1p'
/usr/bin/ffmpeg -v error -f lavfi -i color=s=320x180:d=1 -c:v libx264 -pix_fmt yuv420p "$tmp/test.mp4"
/usr/bin/ffmpeg -v error -xerror -i "$tmp/test.mp4" -f null -
echo "MP4 encode and decode passed. Launching editor."
cd "$HOME"
/usr/bin/openmapvideo &
pid=$!
sleep 10
kill -0 "$pid"
echo "Editor running after 10 seconds."
wait "$pid"
echo "Editor closed normally."
