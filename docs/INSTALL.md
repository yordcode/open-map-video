# Install Open Map Video 1.0

Download the installer and its checksum (`.deb.sha256` on Linux or `SHA256SUMS.txt` on Mac and Windows) from the **same release** in this repository. GitHub's automatic “Source code” archives contain code for developers. All packages include the editor and offline maps. Linux uses the distribution’s FFmpeg package. The Mac and Windows installers include FFmpeg.

| Computer | File |
| --- | --- |
| Mac with Apple silicon | `Open-Map-Video-macOS-arm64.dmg` |
| Windows 11 on Arm, including Parallels on Apple silicon | `Open-Map-Video-Windows-arm64.exe` |
| Windows 11 on Intel or AMD x64 | `Open-Map-Video-Windows-x64.exe` |
| Debian Linux on ARM64, including Kali on Apple silicon | `Open-Map-Video-Linux-arm64.deb` |
| Debian Linux on Intel or AMD x64 | `Open-Map-Video-Linux-amd64.deb` |

On Mac, check **Apple menu → About This Mac → Chip**. On Windows, check **Settings → System → About → System type**. Use one installer per computer. The Windows builds share an installation folder. Intel Macs and 32-bit Windows are outside this release.

## Verify the download

These builds have no verified publisher signature. The Mac download has an ad hoc signature covering the app and its resources. It has no Apple Developer ID or notarization. macOS may still block it. Checksums detect changes to the downloaded files. They cannot verify the publisher on their own.

In Terminal on macOS, from the folder containing both downloads, run

```sh
shasum -a 256 "Open-Map-Video-macOS-arm64.dmg"
```

On Windows, open PowerShell in the download folder and run the command for your installer.

```powershell
Get-FileHash -Algorithm SHA256 .\Open-Map-Video-Windows-arm64.exe
```

```powershell
Get-FileHash -Algorithm SHA256 .\Open-Map-Video-Windows-x64.exe
```

Compare all 64 hexadecimal characters with the entry for that file in `SHA256SUMS.txt`. Letter case does not matter. Stop if the values differ, the source is unfamiliar, or security software reports malware.

## macOS

If an earlier download says the app is damaged, discard that copy and download the replacement DMG and checksum file together. If the new copy still shows a damage or malware alert, stop. Leave macOS protections enabled.

1. Save your work and quit the previous version. If replacing it, move the old app from Applications to Trash.
2. Open the DMG. Drag **Open Map Video** to **Applications** and eject the disk image.
3. Launch **Open Map Video** from Applications.
4. If macOS says the developer cannot be verified, review [Apple's guidance](https://support.apple.com/en-us/102445). Only if you trust the download, open **System Settings → Privacy & Security** and choose **Open Anyway** if offered. Confirm the app name. Leave system security settings enabled.

## Windows 11

1. Save your project and close the editor. To switch architectures, first remove **Open Map Video** in **Settings → Apps → Installed apps**. Preserve your data if prompted.
2. Open the matching setup EXE. Windows may show an unknown publisher warning. Review [Microsoft's explanation](https://learn.microsoft.com/windows/apps/package-and-deploy/smartscreen-reputation). If Windows or your administrator blocks installation, leave protection enabled and stop.
3. Select **Next**, review the destination folder, then select **Next**.
4. Choose the Start menu folder and select **Install**. When setup reports completion, select **Next**.
5. Choose whether to launch the app and create a desktop shortcut. Select **Finish**.

## Linux

Use a 64-bit Debian 13 or compatible desktop with a Vulkan driver. You may need an internet connection during installation to fetch FFmpeg, graphics drivers and other dependencies. After installation you can edit and export offline.

1. Save your work and close Open Map Video. In the folder containing the download, run `dpkg --print-architecture`. Choose the file ending in `arm64.deb` or `amd64.deb` to match.
2. Run `sha256sum "Open-Map-Video-Linux-$(dpkg --print-architecture).deb"`. Compare the full hash with the supplied checksum. Stop if they differ.
3. Run `sudo apt install "./Open-Map-Video-Linux-$(dpkg --print-architecture).deb"`. Check the proposed changes before proceeding.
4. Open **Open Map Video** from the applications menu or run `openmapvideo`. To open an existing project, run `openmapvideo "My journey.omv"`.

Linux can display saved people masks. Generating new people masks requires Windows or macOS. For MP4 export, the system FFmpeg must support libx264 and AAC.

## First project

1. Choose **New**, then select the video layout. Zoom the map or use **Find a place**.
2. Select **Pin** and click the map. Choose **Play** to preview the timeline.
3. Choose **Save** to create an `.omv` project. Choose **Save portable bundle** when moving a project with linked files. Keep the project and its sibling `.assets` folder together.
4. Choose **Export…**, select **MP4**, **1080p** and **30 fps**, then **Export…** again. Pick a new filename and wait for **Export finished**.

Without internet access, map detail depends on the bundled imagery and local cache. See [map sources and usage](../THIRD_PARTY.md). For a blank preview or export failure, check your graphics driver and ensure the complete app is installed. Copying only the Windows EXE leaves out the encoder.

To uninstall, quit the app. On macOS move the app to Trash. On Windows use **Installed apps**. On Linux run `sudo apt remove openmapvideo`. Back up projects and linked media separately.
