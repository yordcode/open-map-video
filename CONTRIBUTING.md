# Contributing

Start with the [build guide](docs/BUILD.md). Keep changes focused and include a small test or reproducible example. For changes to the editor, check keyboard navigation, both themes and a narrow window. For rendering changes, compare the preview with exported frames. Keep existing projects readable and preserve linked files, undo and offline behavior.

Run both locked test commands in the build guide. State the OS, CPU architecture, tests run and anything still unverified in your pull request. For a bug report, include the app version, steps, expected result and what happened. Use a small example you have permission to share.

Include source, authorship, license, modifications and required credits with any new asset. If Rust dependencies change, fetch the locked dependencies and run `python3 scripts/build-rust-notices.py`. Review the resulting notices. Never commit private projects, credentials, downloaded map caches, local test logs or installers.

See [security reporting](SECURITY.md) for suspected vulnerabilities.
