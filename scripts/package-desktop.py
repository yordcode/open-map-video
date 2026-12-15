#!/usr/bin/env python3
"""Build an Open Map Video installer with a platform-appropriate FFmpeg."""
import argparse
import json
import os
from pathlib import Path
import platform
import re
import shutil
import struct
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parent.parent


def run(*args, capture=False, env=None):
    return subprocess.run(
        args, cwd=ROOT, env=env, check=True, text=True, capture_output=capture
    ).stdout


def release_build_env():
    """Keep absolute developer paths out of Rust diagnostics in shipped binaries."""
    env = os.environ.copy()
    flags = env.get("CARGO_ENCODED_RUSTFLAGS")
    args = flags.split("\x1f") if flags else env.get("RUSTFLAGS", "").split()
    # rustc uses the last matching prefix. Keep paths with spaces in one argument.
    for path, label in [(Path.home(), "/home/build"), (ROOT, "/src/openmapvideo")]:
        args.append(f"--remap-path-prefix={path}={label}")
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(args)
    return env


def encoder_check(ffmpeg, system):
    # The app is MIT and ships FFmpeg beside it under the LGPL: a GPL or nonfree build cannot be redistributed with these notices.
    configuration = run(str(ffmpeg), "-hide_banner", "-version", capture=True)
    restricted = [flag for flag in ("--enable-gpl", "--enable-nonfree") if flag in configuration]
    if restricted:
        raise ValueError(f"FFmpeg must be an LGPL build; this one was configured with {', '.join(restricted)}")
    listing = run(str(ffmpeg), "-hide_banner", "-encoders", capture=True)
    available = set(re.findall(r"^ [VAS][A-Z.]{5}\s+(\S+)", listing, re.MULTILINE))
    h264 = "h264_videotoolbox" if system == "Darwin" else "h264_mf"
    missing = {h264, "aac", "libvpx-vp9", "libopus", "gif", "pam"} - available
    if missing:
        raise ValueError(f"FFmpeg is missing: {', '.join(sorted(missing))}")


def windows_target(executable):
    with executable.open("rb") as source:
        header = source.read(64)
        if len(header) == 64 and header[:2] == b"MZ":
            source.seek(struct.unpack_from("<I", header, 60)[0])
            signature = source.read(6)
            if len(signature) == 6 and signature[:4] == b"PE\0\0":
                machine = struct.unpack_from("<H", signature, 4)[0]
                target = {
                    0x8664: "x86_64-pc-windows-gnullvm",
                    0xAA64: "aarch64-pc-windows-gnullvm",
                }.get(machine)
                if target:
                    return target
    raise ValueError(f"Expected an x64 or ARM64 Windows executable: {executable}")


def windows_bundle_target(executable, ffmpeg):
    target = windows_target(executable)
    encoder_target = windows_target(ffmpeg)
    if encoder_target != target:
        raise ValueError(f"Windows application targets {target}, but FFmpeg targets {encoder_target}.")
    return target


def installer_config(metadata, output, ffmpeg, system, apple_identity, ffmpeg_notices, ffmpeg_sources=None):
    package = next(entry for entry in metadata["packages"] if entry["name"] == "openmapvideo")
    config = dict(package["metadata"]["packager"])
    app_name = "openmapvideo.exe" if system == "Windows" else "openmapvideo"
    executable = Path(metadata["target_directory"]) / "release" / app_name
    ffmpeg_name = "ffmpeg.exe" if system == "Windows" else "ffmpeg"
    resources = list(config["resources"])
    resources.append({"src": str(ffmpeg), "target": ffmpeg_name})
    resources.append({"src": str(ffmpeg_notices), "target": "ffmpeg-notices"})
    if ffmpeg_sources:
        resources.append({"src": str(ffmpeg_sources), "target": "ffmpeg-sources"})
    config.pop("out-dir", None)
    config.update(
        name=package["name"],
        version=package["version"],
        outDir=str(output),
        binaries=[{"path": str(executable), "main": True}],
        resources=resources,
        formats=["dmg" if system == "Darwin" else "nsis"],
    )
    config["fileAssociations"] = [{
        "extensions": ["omv"],
        "name": "Open Map Video Project",
        "description": "Open Map Video Project",
        "role": "editor",
    }]
    if system == "Windows":
        config["nsis"] = {**config.get("nsis", {}), "template": str(ROOT / "scripts/nsis/installer.nsi")}
    if apple_identity:
        config["macos"] = {**config.get("macos", {}), "signingIdentity": apple_identity}
    return config


def package_adhoc_mac(config, output, env):
    """Seal the complete app, including its resources, before creating the disk image."""
    output.mkdir(parents=True, exist_ok=True)
    name = config["product-name"]
    arch = {"arm64": "aarch64"}.get(platform.machine(), platform.machine())
    dmg = output / f"{name}_{config['version']}_{arch}.dmg"
    with tempfile.TemporaryDirectory(dir=output) as tmp:
        staging = Path(tmp)
        bundle_config = {**config, "formats": ["app"], "outDir": tmp}
        run("cargo", "packager", "--config", json.dumps(bundle_config), env=env)
        app = staging / f"{name}.app"
        run("codesign", "--force", "--sign", "-", str(app / "Contents/Resources/ffmpeg"))
        run("codesign", "--force", "--sign", "-", str(app))
        run("codesign", "--verify", "--deep", "--strict", str(app))
        image = staging / "image"
        image.mkdir()
        app.rename(image / app.name)
        (image / "Applications").symlink_to("/Applications")
        run("hdiutil", "create", "-srcfolder", str(image), "-volname", name,
            "-format", "UDZO", str(staging / "release.dmg"))
        run("hdiutil", "verify", str(staging / "release.dmg"))
        (staging / "release.dmg").replace(dmg)


def notarize_dmg(dmg, profile):
    run("codesign", "--verify", "--strict", str(dmg))
    result = json.loads(
        run(
            "xcrun", "notarytool", "submit", str(dmg), "--keychain-profile", profile,
            "--wait", "--output-format", "json", capture=True,
        )
    )
    if result.get("status") != "Accepted":
        raise ValueError(f"Apple rejected the disk image: {result.get('status')} ({result.get('id')})")
    run("xcrun", "stapler", "staple", str(dmg))
    run("xcrun", "stapler", "validate", str(dmg))


def verify_authenticode(executable, thumbprint, env):
    run(
        "powershell.exe", "-NoLogo", "-NoProfile", "-NonInteractive", "-Command",
        "$ErrorActionPreference = 'Stop'; "
        "$signature = Get-AuthenticodeSignature -LiteralPath $env:OMV_SIGNING_PATH; "
        "if ($signature.Status -ne 'Valid' -or "
        "$signature.SignerCertificate.Thumbprint -ne $env:OMV_SIGNING_THUMBPRINT -or "
        "-not $signature.TimeStamperCertificate) { "
        'throw "Authenticode verification failed for $env:OMV_SIGNING_PATH '
        '($($signature.StatusMessage))" }',
        env={
            **env,
            "OMV_SIGNING_PATH": str(executable),
            "OMV_SIGNING_THUMBPRINT": thumbprint,
        },
    )


def package_signed_windows(config, output, thumbprint, timestamp_url, env):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".signing-", dir=output) as staging:
        staging = Path(staging)
        executable = Path(config["binaries"][0]["path"]).with_suffix(".exe")
        app = staging / executable.name
        shutil.copyfile(executable, app)
        installer_dir = staging / "installer"
        windows = {
            **config.get("windows", {}),
            # cargo-packager's built-in SignTool discovery does not recognize ARM64.
            "signCommand": (
                f"signtool.exe sign /fd SHA256 /sha1 {thumbprint} "
                f"/tr {timestamp_url} /td SHA256 %1"
            ),
        }
        signed_config = {
            **config,
            "binaries": [{"path": str(app), "main": True}],
            "outDir": str(installer_dir),
            "windows": windows,
        }
        run("cargo", "packager", "--config", json.dumps(signed_config), env=env)
        installers = list(installer_dir.glob("*-setup.exe"))
        if len(installers) != 1:
            raise ValueError(f"Expected one NSIS installer, found {len(installers)}.")
        installer = installers[0]
        verify_authenticode(app, thumbprint, env)
        verify_authenticode(installer, thumbprint, env)
        installer.replace(output / installer.name)
        print(f"Verified signed installer: {output / installer.name}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ffmpeg", type=Path, required=True)
    parser.add_argument("--ffmpeg-notices", type=Path, required=True, help="Directory of licence notices for the supplied encoder")
    parser.add_argument(
        "--ffmpeg-sources", type=Path,
        help="Directory of the encoder's source archives to ship; without it the notices need a SOURCE* written offer",
    )
    parser.add_argument(
        "--prebuilt-windows", type=Path, metavar="EXE",
        help="Package a prebuilt Windows executable into an unsigned NSIS QA installer",
    )
    parser.add_argument("--out-dir", type=Path, default=ROOT / "target/packaging/out")
    parser.add_argument("--signing-identity", default=os.environ.get("APPLE_SIGNING_IDENTITY"))
    parser.add_argument("--notary-profile", default=os.environ.get("APPLE_KEYCHAIN_PROFILE"))
    parser.add_argument(
        "--windows-cert-thumbprint", metavar="SHA1",
        help="Sign a native Windows release with this installed code-signing certificate",
    )
    parser.add_argument(
        "--windows-timestamp-url", metavar="URL",
        help="RFC 3161 timestamp URL from the Windows signing provider",
    )
    args = parser.parse_args()
    host = platform.system()
    system = "Windows" if args.prebuilt_windows else host
    if system not in {"Darwin", "Windows"}:
        parser.error("Run a native build on macOS or Windows, or supply --prebuilt-windows.")
    if bool(args.signing_identity) != bool(args.notary_profile):
        parser.error("Provide both a Developer ID signing identity and a notarytool keychain profile.")
    if args.signing_identity and system != "Darwin":
        parser.error("Apple signing options are for macOS packages.")
    thumbprint, timestamp_url = args.windows_cert_thumbprint, args.windows_timestamp_url
    if bool(thumbprint) != bool(timestamp_url):
        parser.error("Provide both the Windows certificate thumbprint and timestamp URL.")
    if thumbprint:
        if host != "Windows" or args.prebuilt_windows:
            parser.error("Windows signing requires a native Windows release build.")
        thumbprint = "".join(thumbprint.split()).upper()
        if not re.fullmatch(r"[0-9A-F]{40}", thumbprint):
            parser.error("The Windows certificate thumbprint must be a 40-digit SHA-1 hash.")
        if not re.fullmatch(r"https?://[A-Za-z0-9.:/_~-]+", timestamp_url):
            parser.error("Provide an HTTP or HTTPS timestamp URL without a query or fragment.")
        if not shutil.which("signtool.exe"):
            parser.error("Put the Windows SDK's signtool.exe on PATH before signing.")
    ffmpeg, output = args.ffmpeg.resolve(), args.out_dir.resolve()
    try:
        if not ffmpeg.is_file():
            raise ValueError(f"FFmpeg binary not found: {ffmpeg}")
        notices = args.ffmpeg_notices.resolve()
        if not notices.is_dir():
            raise ValueError(f"FFmpeg notices directory not found: {notices}")
        sources = args.ffmpeg_sources.resolve() if args.ffmpeg_sources else None
        if sources is not None and not sources.is_dir():
            raise ValueError(f"FFmpeg sources directory not found: {sources}")
        if sources is None and not any(path.name.upper().startswith("SOURCE") for path in notices.iterdir()):
            raise ValueError("Ship the encoder sources with --ffmpeg-sources, or add a SOURCE written offer to the notices")
        prebuilt = args.prebuilt_windows.resolve() if args.prebuilt_windows else None
        target = windows_bundle_target(prebuilt, ffmpeg) if prebuilt else None
        if not prebuilt or host == "Windows":
            encoder_check(ffmpeg, system)
        else:
            print("QA package only. Encoder execution and installation require Windows.")
        metadata = json.loads(
            run("cargo", "metadata", "--locked", "--no-deps", "--format-version", "1", capture=True)
        )
        config = installer_config(metadata, output, ffmpeg, system, args.signing_identity, notices, sources)
        if prebuilt:
            config["binaries"] = [{"path": str(prebuilt), "main": True}]
            config["targetTriple"] = target
        else:
            run("cargo", "build", "--release", "--locked", env=release_build_env())
            if system == "Windows":
                windows_bundle_target(Path(config["binaries"][0]["path"]), ffmpeg)
        env = os.environ.copy()
        if system == "Darwin":
            # Use cargo-packager's headless DMG mode so Finder leaves the staging volume alone.
            env["CI"] = "true"
        if args.notary_profile:
            env["APPLE_KEYCHAIN_PROFILE"] = args.notary_profile
        if thumbprint:
            package_signed_windows(config, output, thumbprint, timestamp_url, env)
        elif system == "Darwin" and not args.signing_identity:
            package_adhoc_mac(config, output, env)
        else:
            run("cargo", "packager", "--config", json.dumps(config), env=env)
        if args.notary_profile:
            architecture = {"arm64": "aarch64"}.get(platform.machine(), platform.machine())
            dmg = output / f"{config['product-name']}_{config['version']}_{architecture}.dmg"
            if not dmg.is_file():
                raise ValueError(f"No disk image was produced in {output}")
            notarize_dmg(dmg, args.notary_profile)
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Packaging failed: {error}\n")


if __name__ == "__main__":
    main()
