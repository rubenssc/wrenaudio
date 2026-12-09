# Code Signing Policy

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

> **Status:** SignPath Foundation enrollment is in progress. Once approved and enabled in `.github/workflows/release.yml`, official Windows release binaries and installers published on GitHub Releases will carry a SignPath Foundation Authenticode signature. Releases prior to enrollment (such as `v0.1.0`) remain unsigned and verifiable via `SHA256SUMS.txt`.

## Scope of Signed Artifacts

Only official WrenAudio Windows release artifacts built from tagged commits in the public repository (`https://github.com/rubenssc/wrenaudio`) are submitted for signing:

- `wrenaudio.exe` (included in `wrenaudio-<version>-windows-x64-portable.zip` and bundled inside the installer)
- `WrenAudio-Setup-<version>-x64.exe` (Inno Setup 6 per-user Windows installer)

The post-compile two-stage flow does not separately sign Inno Setup's embedded uninstaller (`unins000.exe`).

All binaries are compiled transparently from public source code on GitHub-hosted `windows-latest` runners via `.github/workflows/release.yml`. Private signing keys are never exported or stored in the repository or CI secrets.

## Team Roles and Security Controls

WrenAudio enforces role accountability and account security across source control and signing:

- **Authors / Committers:** `@rubenssc` (Ruben Chaudhary)
- **Reviewers:** `@rubenssc` (reviews all external pull requests and dependency updates before merging)
- **Approvers:** `@rubenssc` (reviews and approves SignPath release signing requests originating from tagged GitHub Actions runs)

All accounts with repository write access or SignPath approval permissions enforce Multi-Factor Authentication (MFA) on both GitHub and SignPath.

## Privacy Policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

Specifically:

- WrenAudio operates strictly over the user's local network (Wi-Fi LAN or user-configured private VPN) between devices explicitly paired by the user via QR code or 6-digit PIN.
- WrenAudio contains no telemetry, analytics SDKs, crash-reporting endpoints, advertising libraries, or cloud relays.
- Configuration and diagnostic logs are stored strictly locally on the user's machine (`%APPDATA%\WrenAudio\`).

## License and Distribution

WrenAudio is free and open-source software, dual-licensed under the OSI-approved [MIT License](../LICENSE-MIT) or [Apache License, Version 2.0](../LICENSE-APACHE), with no commercial dual-licensing or proprietary components.

## Security Reporting

To report a security vulnerability or suspected signing issue, please use GitHub Security Advisories as described in [SECURITY.md](../SECURITY.md).
