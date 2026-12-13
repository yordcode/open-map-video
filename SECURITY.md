# Security and privacy

Use **Security → Report a vulnerability** on the project's GitHub repository if private reports are enabled. Otherwise contact the maintainer through [yord.dev](https://yord.dev) to arrange a private channel. Keep exploit details, personal media, precise locations and secrets out of public issues.

Include the affected version, OS, architecture, impact and the smallest safe reproduction you can provide. Remove sensitive paths and coordinates from logs and screenshots. Do not send private project bundles.

## Local files and network access

The editor saves projects, recovery snapshots and caches locally. Project files can include locations and paths to external media. Portable bundles can contain copies of those files. Review them before sharing.

Online maps request tiles for the area in view, including during export. Search, routing and boundary lookups may send queries or coordinates to third-party services. See the [editor guide](docs/EDITOR.md) and [map providers](THIRD_PARTY.md). Disconnect before opening a sensitive project if you need to prevent online requests.

Use installers from the project's own release page and [verify the checksum](docs/INSTALL.md#verify-the-download). Version 1.0 has no verified publisher signature. Keep system protections enabled. Open only projects, media and archives you trust.
