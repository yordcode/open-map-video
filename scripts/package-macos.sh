#!/bin/bash
# Build the .dmg with a bundled LGPL encoder, its notices and its sources.
# Override with FFMPEG_DIR=/path/to/build (holding ffmpeg, notices/ and sources/).
set -euo pipefail
cd "$(dirname "$0")/.."
dir="${FFMPEG_DIR:-target/packaging/ffmpeg-macos-arm64-qa}"
exec python3 scripts/package-desktop.py --ffmpeg "$dir/ffmpeg" --ffmpeg-notices "$dir/notices" --ffmpeg-sources "$dir/sources" "$@"
