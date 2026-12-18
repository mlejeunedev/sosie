# Packaging the desktop app

Each script fetches the NER model (pinned revisions, checked by SHA-256), builds the app and writes its package to `target/dist/`. Packages include the model: about 1.1 GB once installed.

| System | Command | Package |
|---|---|---|
| macOS, Apple Silicon | `macos/bundle.sh aarch64-apple-darwin` | `.dmg` |
| macOS, Intel | `macos/bundle.sh x86_64-apple-darwin` | `.dmg` |
| Windows x86_64 | `windows/bundle.sh` (Git Bash, Inno Setup 6) | installer `.exe` |
| Linux x86_64 | `linux/bundle.sh` (on Linux) | `.deb` and `.tar.gz` |

Both macOS packages can be built on either kind of Mac (`rustup target add …`). Windows and Linux packages are built on their own system, by `.github/workflows/desktop.yml`:

- manual run (Actions tab): builds everything, packages downloadable for 3 days;
- tag `desktop-v0.1.0`: builds everything into a **draft** release, published by hand.

The version comes from `apps/sosie-desktop/Cargo.toml`.

## Signing

Without signing, the app runs but the system warns on first launch: macOS blocks it until it is allowed in System Settings > Privacy & Security, Windows SmartScreen shows "unknown publisher".

macOS, with a paid Apple Developer account:

```sh
xcrun notarytool store-credentials sosie   # once
SIGN_IDENTITY="Developer ID Application: NAME (TEAMID)" NOTARY_PROFILE=sosie \
  apps/sosie-desktop/packaging/macos/bundle.sh aarch64-apple-darwin
```

The workflow does not sign yet: it needs the certificates as repository secrets.

## Icons

`icons/` is made from the desktop icon sources in `docs/icons/desktop/`: `sosie.icns` (macOS, built with `iconutil` from the 16 to 1024 px PNGs), `sosie.ico` (Windows) and `sosie.png` (Linux and the window icon, 256 px).
