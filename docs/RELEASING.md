# Releasing WrenAudio

This guide covers publishing WrenAudio to GitHub and cutting signed Windows and Android releases.

## 1. GitHub repository setup

Keep repo-local Git identity isolated from any global configuration:

```powershell
git config --local user.name
git config --local user.email
git remote add origin https://github.com/rubenssc/wrenaudio.git
git push -u origin main
```

Verify that both CI workflows (`.github/workflows/ci-windows.yml` and `.github/workflows/ci-android.yml`) pass on `main` before tagging a release.

## 2. Android release signing secrets

Release APKs must be signed with a persistent release keystore so users can upgrade in place without reinstalling. Store the `.jks` keystore safely outside the repository (never commit `.jks`, `.keystore`, or `android/keystore.properties`).

Configure these four repository secrets in GitHub under **Settings > Secrets and variables > Actions**:

| Secret | Value |
| --- | --- |
| `WRENAUDIO_KEYSTORE_BASE64` | Base64-encoded `.jks` file (`[Convert]::ToBase64String([IO.File]::ReadAllBytes("<path-to-jks>"))`) |
| `WRENAUDIO_KEYSTORE_PASSWORD` | Keystore password |
| `WRENAUDIO_KEY_ALIAS` | Signing key alias (for example `wrenaudio`) |
| `WRENAUDIO_KEY_PASSWORD` | Key password |

For local signed builds, place the same values in an untracked `android/keystore.properties` file:

```properties
storeFile=C:/Users/<you>/.wrenaudio-release/wrenaudio-release.jks
storePassword=<keystore-password>
keyAlias=wrenaudio
keyPassword=<key-password>
```

## 3. Windows code signing (SignPath Foundation)

`.github/workflows/release.yml` supports automated 2-stage Authenticode signing via [SignPath Foundation](https://signpath.org/) (signs `wrenaudio.exe` first, packages the portable ZIP and Inno Setup installer, then signs `WrenAudio-Setup-<version>-x64.exe` and verifies both signatures with `Get-AuthenticodeSignature`).

Signing stays off until `SIGNPATH_ENABLED` is set to `true`, so unsigned releases continue to work while the SignPath Foundation application is pending.

### SignPath project setup (after approval)

1. Install the **SignPath GitHub App** on `rubenssc/wrenaudio`.
2. In SignPath, create project `wrenaudio` with a `release-signing` policy linked to `.github/workflows/release.yml` on GitHub-hosted runners and two artifact configurations:
   - **`wrenaudio-binary`**:
     ```xml
     <artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
       <zip-file>
         <pe-file path="wrenaudio.exe">
           <authenticode-sign/>
         </pe-file>
       </zip-file>
     </artifact-configuration>
     ```
   - **`wrenaudio-installer`**:
     ```xml
     <artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
       <zip-file>
         <pe-file path="WrenAudio-Setup-*.exe">
           <authenticode-sign/>
         </pe-file>
       </zip-file>
     </artifact-configuration>
     ```
3. Configure the GitHub repository secret and variables under **Settings > Secrets and variables > Actions**:

| Kind | Name | Value |
| --- | --- | --- |
| Secret | `SIGNPATH_API_TOKEN` | API token from your SignPath submitter account |
| Variable | `SIGNPATH_ENABLED` | `true` |
| Variable | `SIGNPATH_ORGANIZATION_ID` | Your SignPath Organization ID |
| Variable | `SIGNPATH_PROJECT_SLUG` | `wrenaudio` (default if omitted) |
| Variable | `SIGNPATH_SIGNING_POLICY_SLUG` | `release-signing` (default if omitted) |
| Variable | `SIGNPATH_BINARY_ARTIFACT_CONFIG` | `wrenaudio-binary` (default if omitted) |
| Variable | `SIGNPATH_INSTALLER_ARTIFACT_CONFIG` | `wrenaudio-installer` (default if omitted) |

4. Once the first SignPath-signed release is published, remove the unsigned SmartScreen `[!NOTE]` from `README.md` and update the status banner in `docs/CODE_SIGNING_POLICY.md`.

## 4. Cutting a GitHub Release

1. Update version numbers if bumping past `0.1.0`:
   - `windows/Cargo.toml` (`workspace.package.version`)
   - `windows/crates/wrenaudio-app/assets/wrenaudio.rc` (`FILEVERSION`, `PRODUCTVERSION`, `FileVersion`, `ProductVersion`)
   - `android/app/build.gradle.kts` (`versionCode`, `versionName`)
   - `CHANGELOG.md`
2. Commit the version bump on `main`, then create and push an annotated tag:
   ```powershell
   git tag -a v0.1.0 -m "WrenAudio v0.1.0"
   git push origin main --tags
   ```
3. `.github/workflows/release.yml` automatically runs tests, builds and verifies the artifacts, generates `SHA256SUMS.txt`, and publishes the GitHub Release with:
   - `WrenAudio-Setup-<version>-x64.exe` (Inno Setup 6 Windows installer)
   - `wrenaudio-<version>-windows-x64-portable.zip` (portable Windows binary)
   - `wrenaudio-<version>-android.apk` (signed Android release APK)
   - `SHA256SUMS.txt`

## 5. Packaging a release locally

Run the local packager from the repository root to produce the same release bundle under `dist/v<version>/`:

```powershell
.\scripts\build-release.ps1 -Version 0.1.0
```

Pass `-SkipBuild` to package already-built Windows and Android release artifacts without rebuilding. Installing Inno Setup 6 locally enables `WrenAudio-Setup-<version>-x64.exe` generation in addition to the portable zip and signed APK.
