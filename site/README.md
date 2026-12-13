# GitHub Pages

The landing page introduces the editor, offers three downloads and shows the editor with a photo card and routes across Asia. Installation help and provider credits follow the screenshot. The page uses local assets and requires no JavaScript.

## Preview privately

From the workspace root, run

```sh
python3 scripts/build-site.py
python3 -m http.server 4173 --bind 127.0.0.1 --directory target/pages-preview
```

Open http://127.0.0.1:4173/. This mode requires the local v1.0.0 QA installers and draft archives. It checks the copied files against both original manifests. Keep this folder private.

## Prepare public files

1. Include `site/` and `scripts/build-site.py` in the GitHub checkout. Replace OWNER/REPO below with the actual repository.
2. Run `python3 scripts/build-site.py --repository OWNER/REPO`. This only builds static files in `target/pages/`. It does not upload files or create a release.
3. Resolve the release checklist before distribution. Verify that the v1.0.0 tag includes `THIRD_PARTY.md` and that the release assets match the following names. Generate checksums using the final filenames and binaries.
   - `Open-Map-Video_1.0.0_aarch64.dmg`
   - `openmapvideo_1.0.0_x64-setup.exe`
   - `openmapvideo_1.0.0_arm64-setup.exe`
   - `Open-Map-Video-1.0.0-encoder-sources.zip`
   - `SHA256SUMS.txt`
4. Once publication is authorized, check each release link and deploy only the contents of `target/pages/` to GitHub Pages. The source button opens the repository.
