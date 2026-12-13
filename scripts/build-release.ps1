[CmdletBinding()]
param(
    [string]$Version,
    [switch]$SkipBuild,
    [switch]$SkipTests,
    [string]$OutputRoot = "dist"
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

function Find-InnoCompiler {
    $command = Get-Command ISCC.exe -CommandType Application -ErrorAction SilentlyContinue
    if ($command) {
        return $command.Source
    }
    foreach ($directory in @(
        ${env:ProgramFiles(x86)}
        $env:ProgramFiles
        (Join-Path $env:LOCALAPPDATA "Programs")
    )) {
        if ($directory) {
            $candidate = Join-Path $directory "Inno Setup 6\ISCC.exe"
            if (Test-Path -LiteralPath $candidate -PathType Leaf) {
                return $candidate
            }
        }
    }
}

$repo = Split-Path -Parent $PSScriptRoot
$windowsDir = Join-Path $repo "windows"
$androidDir = Join-Path $repo "android"
$manifest = Get-Content -LiteralPath (Join-Path $windowsDir "Cargo.toml") -Raw
$workspacePackage = [regex]::Match($manifest, '(?ms)^[ \t]*\[workspace\.package\][ \t]*(?:#[^\r\n]*)?\r?\n(?<body>.*?)(?=^[ \t]*\[|\z)')
$cargoVersion = [regex]::Match($workspacePackage.Groups['body'].Value, '(?m)^[ \t]*version[ \t]*=[ \t]*"([^"]+)"').Groups[1].Value
if (-not $cargoVersion) {
    throw "Could not read workspace.package.version from windows/Cargo.toml."
}
if (-not $PSBoundParameters.ContainsKey("Version")) {
    $Version = $cargoVersion
}
if ($Version -cnotmatch '\A[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?\z') {
    throw "Expected a version such as 0.1.0."
}
if ($Version -cne $cargoVersion) {
    throw "Release version $Version does not match workspace.package.version ($cargoVersion)."
}
$gradle = Get-Content -LiteralPath (Join-Path $androidDir "app\build.gradle.kts") -Raw
$androidVersion = [regex]::Match($gradle, '(?m)^[ \t]*versionName[ \t]*=[ \t]*"([^"]+)"').Groups[1].Value
if ($Version -cne $androidVersion) {
    throw "Release version $Version does not match Android versionName ($androidVersion)."
}

if (-not [IO.Path]::IsPathRooted($OutputRoot)) {
    $OutputRoot = Join-Path $repo $OutputRoot
}
$output = [IO.Path]::GetFullPath((Join-Path $OutputRoot "v$Version"))
$localSdk = Join-Path $env:LOCALAPPDATA "Android\Sdk"
$sdkRoot = if ($env:ANDROID_HOME) {
    $env:ANDROID_HOME
} elseif ($env:ANDROID_SDK_ROOT) {
    $env:ANDROID_SDK_ROOT
} else {
    $localSdk
}
$studioJava = Join-Path $env:ProgramFiles "Android\Android Studio\jbr"
if (-not $env:JAVA_HOME -and (Test-Path -LiteralPath $studioJava -PathType Container)) {
    $env:JAVA_HOME = $studioJava
}

if (-not $SkipBuild) {
    $env:TEMP = Join-Path $env:LOCALAPPDATA "Temp"
    $env:TMP = $env:TEMP
    if (-not $env:ANDROID_HOME -and (Test-Path -LiteralPath $sdkRoot -PathType Container)) {
        $env:ANDROID_HOME = $sdkRoot
    }
    if (-not (Get-Command windres.exe, x86_64-w64-mingw32-windres.exe -ErrorAction SilentlyContinue)) {
        $mingw = Join-Path $env:LOCALAPPDATA "Microsoft\WinGet\Packages\BrechtSanders.WinLibs.POSIX.UCRT_Microsoft.Winget.Source_8wekyb3d8bbwe\mingw64\bin"
        if (Test-Path -LiteralPath $mingw -PathType Container) {
            $env:PATH = "$mingw;$env:PATH"
        }
    }
    $cmakeBin = Join-Path $env:ProgramFiles "CMake\bin"
    if ((Test-Path -LiteralPath $cmakeBin -PathType Container) -and ($env:PATH -notlike "*$cmakeBin*")) {
        $env:PATH = "$cmakeBin;$env:PATH"
    }
    if (-not $env:CMAKE_GENERATOR -and (Get-Command windres.exe, x86_64-w64-mingw32-windres.exe -ErrorAction SilentlyContinue)) {
        $env:CMAKE_GENERATOR = "MinGW Makefiles"
    }

    if (-not $SkipTests) {
        Push-Location $windowsDir
        try {
            & cargo test --workspace --locked
            if ($LASTEXITCODE -ne 0) {
                throw "Windows tests failed (exit $LASTEXITCODE)."
            }
        } finally {
            Pop-Location
        }

        Push-Location $androidDir
        try {
            & .\gradlew.bat testDebugUnitTest testReleaseUnitTest
            if ($LASTEXITCODE -ne 0) {
                throw "Android JVM tests failed (exit $LASTEXITCODE)."
            }
        } finally {
            Pop-Location
        }
    }

    Push-Location $windowsDir
    try {
        & cargo build --release --bin wrenaudio --locked
        if ($LASTEXITCODE -ne 0) {
            throw "Windows release build failed (exit $LASTEXITCODE)."
        }
    } finally {
        Pop-Location
    }

    Push-Location $androidDir
    try {
        & .\gradlew.bat assembleRelease
        if ($LASTEXITCODE -ne 0) {
            throw "Android release build failed (exit $LASTEXITCODE)."
        }
    } finally {
        Pop-Location
    }
}

$apk = Join-Path $androidDir "app\build\outputs\apk\release\app-release.apk"
if (-not (Test-Path -LiteralPath $apk -PathType Leaf)) {
    throw "Signed app-release.apk was not found. Configure Android release signing and build again."
}

$buildTools = Join-Path $sdkRoot "build-tools"
$apksigner = Get-ChildItem -LiteralPath $buildTools -Directory -ErrorAction SilentlyContinue |
    Sort-Object { ($_.Name -split '-')[0] -as [version] } -Descending |
    ForEach-Object { Join-Path $_.FullName "apksigner.bat" } |
    Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } |
    Select-Object -First 1
if (-not $apksigner) {
    throw "apksigner.bat was not found under $buildTools. Install Android SDK Build-Tools to verify the release APK."
}
& $apksigner verify --min-sdk-version 29 --verbose $apk
if ($LASTEXITCODE -ne 0) {
    throw "Android release APK signature verification failed (exit $LASTEXITCODE)."
}

$targetDir = $env:CARGO_TARGET_DIR
if (-not $targetDir) {
    $targetDir = "target"
}
if (-not [IO.Path]::IsPathRooted($targetDir)) {
    $targetDir = Join-Path $windowsDir $targetDir
}
$binary = [IO.Path]::GetFullPath((Join-Path $targetDir "release\wrenaudio.exe"))
if (-not (Test-Path -LiteralPath $binary -PathType Leaf)) {
    throw "Windows release binary was not found: $binary"
}

[void][IO.Directory]::CreateDirectory($output)
$portable = Join-Path $output "wrenaudio-$Version-windows-x64-portable.zip"
$portableFiles = @(
    $binary
    (Join-Path $repo "LICENSE-MIT")
    (Join-Path $repo "LICENSE-APACHE")
    (Join-Path $repo "README.md")
)
if (Test-Path -LiteralPath $portable) {
    Remove-Item -LiteralPath $portable -Force
}
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [System.IO.Compression.ZipFile]::Open($portable, [System.IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($file in $portableFiles) {
        [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
            $zip,
            $file,
            [IO.Path]::GetFileName($file),
            [System.IO.Compression.CompressionLevel]::Optimal
        )
    }
} finally {
    $zip.Dispose()
}
$artifacts = @($portable)

$iscc = Find-InnoCompiler
if ($iscc) {
    $installer = Join-Path $repo "packaging\windows\wrenaudio.iss"
    & $iscc "/DAppVersion=$Version" "/DBinaryPath=$binary" "/DOutputDir=$output" $installer
    if ($LASTEXITCODE -ne 0) {
        throw "Inno Setup installer build failed (exit $LASTEXITCODE)."
    }
    $artifacts += Join-Path $output "WrenAudio-Setup-$Version-x64.exe"
} else {
    Write-Warning "Inno Setup 6 was not found locally; skipping the Windows installer."
}

$releaseApk = Join-Path $output "wrenaudio-$Version-android.apk"
Copy-Item -LiteralPath $apk -Destination $releaseApk -Force
$artifacts += $releaseApk

$checksums = foreach ($artifact in ($artifacts | Sort-Object)) {
    $hash = Get-FileHash -LiteralPath $artifact -Algorithm SHA256
    "{0}  {1}" -f $hash.Hash.ToLowerInvariant(), [IO.Path]::GetFileName($artifact)
}
[IO.File]::WriteAllText((Join-Path $output "SHA256SUMS.txt"), ($checksums -join "`n") + "`n", [Text.ASCIIEncoding]::new())
