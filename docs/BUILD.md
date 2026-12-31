# Building Open Map Video

Use a current stable Rust toolchain with Cargo (edition 2024), Git and a native C/C++ compiler. The app and model crate each have a lockfile. On Apple silicon install the Xcode Command Line Tools. On Windows use the Visual Studio C++ build tools and Windows SDK for the architecture you want to build. Use a matching Rust host toolchain. There is no need to download map data to compile the editor.

## Linux packages

Build on Debian 13 with a current stable Rust toolchain. Run the following on each target architecture from the repository root.

```sh
sudo apt install build-essential pkg-config cmake libasound2-dev libxkbcommon-dev libwayland-dev libssl-dev dpkg-dev xz-utils
bash scripts/package-linux.sh
```

The package and SHA-256 file go to `target/packaging/linux/`. For an existing GNU/Linux build, pass the executable and output directory as arguments to the script. The package architecture and minimum glibc version come from the executable. FFmpeg is a system dependency on Linux.

For a clean test, copy `scripts/test-linux.sh` beside the package and checksum, then run `bash test-linux.sh` from a desktop terminal. It waits for the editor to close, removes the installed package, clears the current user's Open Map Video cache and installs the new package. It checks the encoder and opens the editor. Projects, recovery files and settings stay in place.

## Local development

Run these commands from the repository root.

```sh
cargo build --locked
cargo test --locked
cargo test --locked --manifest-path crates/model3d/Cargo.toml
cargo run --locked
```

For video and audio features, use a trusted FFmpeg build with VideoToolbox on macOS, Media Foundation on Windows or libx264 on Linux, plus AAC, VP9, Opus, GIF and PAM. Debug builds can use FFmpeg on PATH. For a standalone release executable, place the matching encoder beside it. The Mac app also looks in `Contents/Resources`. Release builds do not search PATH.

```sh
cargo build --release --locked
```

The ordinary test commands skip checks requiring graphics hardware, video, external services or specific media fixtures. Run an individual integration test with the platform encoder available.

```sh
cargo test --locked encodes_webm_with_audio_and_exact_frame_count -- --ignored
```

For an audit of a Mac with the app installed, run `python3 scripts/audit-ui-macos.py`. The optional `--full` suite contacts live services and requires a portrait PNG, portrait video and tracking project. Supply their absolute paths in `OMV_PERSON_FIXTURE`, `OMV_PERSON_VIDEO` and `OMV_TRACKED_FOOTAGE_PROJECT`. These local fixtures are excluded from public source archives. The Windows audit command is a test harness for a staged QA directory.

## Rebuild the encoder

The release companion archive `Open-Map-Video-encoder-sources.zip` includes FFmpeg 9.1, libvpx, Opus, pkgconf, license notices and build settings. Verify its SHA-256 before extracting it. The same source tarballs are also in each Mac and Windows installation's `ffmpeg-sources` directory. The app runs the encoder as a separate program.

From the source repository on an Apple silicon build host, use Bash, make, tar, Perl and the Xcode Command Line Tools. For Windows cross-builds, also install [LLVM-MinGW](https://github.com/mstorsjo/llvm-mingw/releases) with UCRT (the reference toolchain is 20261202). Set the paths below to the extracted directories.

```sh
SOURCES=/path/to/encoder-sources/sources
bash scripts/build-encoder.sh macos-arm64 "$SOURCES"
export OMV_CROSS_COMPILER=/path/to/llvm-mingw/bin
bash scripts/build-encoder.sh windows-arm64 "$SOURCES"
bash scripts/build-encoder.sh windows-x64 "$SOURCES"
```

Run just the command for your target. Each invocation prints a fresh working directory under `/tmp`. The result is `prefix/bin/ffmpeg` or `prefix/bin/ffmpeg.exe`. Save the binary, source archives, configuration and notices together before removing that working directory. Compiler versions, build paths and timestamps can change the executable hash. See the reference settings in the companion archive. These instructions do not claim a byte-identical rebuild.

## Package a desktop build

Use Python 3 and Cargo Packager on the target system. Windows also needs NSIS and a matching encoder. Use an isolated output folder to avoid replacing a tested build.

```sh
cargo install cargo-packager --version 0.11.8 --locked
```

On macOS, arrange the encoder directory with `ffmpeg`, `notices/` and `sources/` together. Then run

```sh
FFMPEG_DIR=/path/to/encoder bash scripts/package-macos.sh --out-dir target/local-mac
```

On Windows, use PowerShell with the paths to the encoder and extracted companion archive.

```powershell
python scripts/package-desktop.py --ffmpeg C:\encoder\ffmpeg.exe --ffmpeg-notices C:\encoder\notices --ffmpeg-sources C:\encoder\sources --out-dir target\local-windows
```

The packaging driver checks codecs and architecture and copies notices into the app. Verify the resulting package on the target OS. Without Developer ID credentials, the Mac packaging script signs FFmpeg and the complete app ad hoc, verifies the resource seal and creates the DMG. Rebuild the DMG after changing any bundled resource. This build procedure does not establish a trusted publisher identity or submit files to Apple. Do not distribute a modified encoder with notices for a different build. See [third-party terms](../THIRD_PARTY.md).
