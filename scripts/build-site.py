"""Build a local preview or static GitHub Pages files. Never upload anything."""
import argparse
import hashlib
from pathlib import Path
import re
import shutil
from urllib.parse import unquote

root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--repository", help="GitHub owner/repository for public links")
repo = parser.parse_args().repository
site = root / "site"
out = root / "target" / ("pages" if repo else "pages-preview")
html = (site / "index.html").read_text(encoding="utf-8")
if repo:
    if not re.fullmatch(r"[A-Za-z0-9-]+/[A-Za-z0-9_-][A-Za-z0-9_.-]*", repo):
        parser.error("Expected owner/repository")
    url = f"https://github.com/{repo}"
    html = html.replace("downloads/Open-Map-Video-1.0.2-source.zip", url)
    html = html.replace("THIRD_PARTY.md", f"{url}/blob/main/THIRD_PARTY.md")
    html = html.replace('href="downloads/', f'href="{url}/releases/latest/download/')
else:
    html = html.replace("Unsigned builds", "Unsigned test builds").replace("↗", "↓")
    files = {}
    packaging = root / "target/packaging"
    for folder in (packaging / "out/v1.0.2", packaging / "github-1.0.2/draft"):
        for line in (folder / "SHA256SUMS.txt").read_text().splitlines():
            digest, name = line.split(maxsplit=1)
            files[Path(name).name] = (folder / name, digest)
    downloads = out / "downloads"
    downloads.mkdir(parents=True, exist_ok=True)
    sums = []
    for name in sorted(set(re.findall(r'href="downloads/([^"]+)"', html)) - {"SHA256SUMS.txt"}):
        name = unquote(name)
        src, expected = files[name]
        dest = downloads / name
        shutil.copy2(src, dest)
        sha = hashlib.sha256()
        with dest.open("rb") as f:
            for chunk in iter(lambda: f.read(1024 * 1024), b""):
                sha.update(chunk)
        if sha.hexdigest() != expected:
            dest.unlink()
            raise SystemExit(f"Checksum mismatch for {name}")
        sums.append(f"{expected}  {name}\n")
    (downloads / "SHA256SUMS.txt").write_text("".join(sums))
    shutil.copy2(root / "THIRD_PARTY.md", out / "credits.txt")
    html = html.replace("THIRD_PARTY.md", "credits.txt")

out.mkdir(parents=True, exist_ok=True)
for asset in ("style.css", "contours.svg", "icon.png", "editor.png", "linux-platform.svg"):
    shutil.copy2(site / asset, out / asset)
(out / ".nojekyll").touch()
(out / "index.html").write_text(html, encoding="utf-8")
print(out / "index.html")
