$ErrorActionPreference = "Stop"

# Build Rust shared libraries for Android ABIs into jniLibs, then build the APK.
# Prerequisites:
#   1. rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
#   2. cargo install cargo-ndk
#   3. Android NDK installed (ANDROID_NDK_HOME set or under %LOCALAPPDATA%\Android\Sdk\ndk)

$jniLibs = Join-Path $PSScriptRoot "android\app\src\main\jniLibs"

Write-Host "Building libdevicelink_android.so via cargo-ndk..." -ForegroundColor Cyan
cargo ndk `
    -t arm64-v8a `
    -t armeabi-v7a `
    -t x86_64 `
    -o $jniLibs `
    build -p devicelink-android --release

Write-Host "Building Android APK via Gradle..." -ForegroundColor Cyan
Push-Location (Join-Path $PSScriptRoot "android")
try {
    & .\gradlew.bat assembleDebug
} finally {
    Pop-Location
}
