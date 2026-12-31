# GitHub Pages

The landing page introduces the editor, offers five downloads and shows the editor with a photo card and routes across Asia. Installation help and provider credits follow the screenshot. The page uses local assets and requires no JavaScript.

## Preview privately

From the workspace root, run

```sh
python3 scripts/build-site.py
python3 -m http.server 4173 --bind 127.0.0.1 --directory target/pages-preview
```

Open http://127.0.0.1:4173/. This mode requires the local v1.0.2 QA installers and draft archives. It checks the copied files against both original manifests. Keep this folder private.

## Prepare public files

1. Include `site/` and `scripts/build-site.py` in the GitHub checkout. Replace OWNER/REPO below with the actual repository.
2. Run `python3 scripts/build-site.py --repository OWNER/REPO`. This only builds static files in `target/pages/`. It does not upload files or create a release.
3. Resolve the release checklist before distribution. Use these exact filenames for every release so the README and website buttons follow GitHub’s latest release. Rename the upload copies before generating checksums. Drafts and prereleases do not activate these links.
   - `Open-Map-Video-macOS-arm64.dmg`
   - `Open-Map-Video-Windows-x64.exe`
   - `Open-Map-Video-Windows-arm64.exe`
   - `Open-Map-Video-Linux-amd64.deb` and its `.deb.sha256` file
   - `Open-Map-Video-Linux-arm64.deb` and its `.deb.sha256` file
   - `Open-Map-Video-encoder-sources.zip`
   - `SHA256SUMS.txt`
4. Once publication is authorized, check each release link and deploy only the contents of `target/pages/` to GitHub Pages. The source button opens the repository.
