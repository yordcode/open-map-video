"""Run the macOS editor checks with the Mac app's encoder."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full", action="store_true",
                        help="Include live map services, GPU, timing and local media fixtures")
    args = parser.parse_args()
    os.chdir(Path(__file__).resolve().parents[1])
    encoder = Path("/Applications/Open Map Video.app/Contents/Resources/ffmpeg")
    if sys.platform != "darwin" or not os.access(encoder, os.X_OK):
        sys.exit(f"Requires macOS and the installed encoder at {encoder}")

    records = subprocess.check_output([
        "cargo", "test", "--release", "--locked", "--offline", "--bin", "openmapvideo",
        "--no-run", "--message-format=json-render-diagnostics",
    ], text=True)
    binary, = [r["executable"] for r in map(json.loads, records.splitlines())
               if r["reason"] == "compiler-artifact" and r["profile"]["test"]
               and r["target"]["name"] == "openmapvideo" and r["executable"]]

    # Keep the release encoder lookup intact without changing Cargo's output.
    with tempfile.TemporaryDirectory() as folder:
        test = Path(folder) / "openmapvideo-tests"
        shutil.copy2(binary, test)
        (test.parent / "ffmpeg").symlink_to(encoder)
        env = dict(os.environ, TMPDIR=folder)
        subprocess.run([test], env=env, check=True)
        if args.full:
            fixtures = {
                "OMV_PERSON_FIXTURE": "target/packaging/people-matte-qa/astronaut.png",
                "OMV_PERSON_VIDEO": "target/packaging/people-matte-qa/clock-fixture.mkv",
                "OMV_TRACKED_FOOTAGE_PROJECT": "target/real-footage-qa/chiang-follower.omv.json",
            }
            for key, path in fixtures.items():
                if not Path(env.setdefault(key, str(Path(path).resolve()))).is_file():
                    sys.exit(f"Set {key} to the missing QA fixture ({path})")
            subprocess.run([test, "--ignored", "--test-threads=1"], env=env, check=True)
            subprocess.run([
                "cargo", "test", "--release", "--locked", "--offline", "--manifest-path",
                "crates/model3d/Cargo.toml", "--", "--include-ignored", "--test-threads=1",
            ], check=True)


if __name__ == "__main__":
    main()
