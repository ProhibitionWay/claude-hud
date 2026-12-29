# Builds the line library for the phone app into android/. `-Apk` builds the app too, `-All` also for the emulator.
param([switch]$Apk, [switch]$All)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { "$env:LOCALAPPDATA\Android\Sdk" }
$bin = "$sdk\ndk\28.2.13676358\toolchains\llvm\prebuilt\windows-x86_64\bin"
if (-not (Test-Path $bin)) { throw "The Android NDK 28.2.13676358 is missing in $sdk" }
$targets = @{ 'aarch64-linux-android' = 'arm64-v8a' }
if ($All) { $targets['x86_64-linux-android'] = 'x86_64' }
$ErrorActionPreference = 'Continue'
foreach ($t in $targets.Keys) {
    Set-Item "env:CARGO_TARGET_$($t.ToUpper().Replace('-', '_'))_LINKER" "$bin\${t}26-clang.cmd"
    $u = $t.Replace('-', '_')
    Set-Item "env:CC_$u" "$bin\clang.exe"
    Set-Item "env:AR_$u" "$bin\llvm-ar.exe"
    cargo build --manifest-path "$root\Cargo.toml" -p claude-phone --release --target $t
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    $to = "$root\android\android\app\src\main\jniLibs\$($targets[$t])"
    New-Item -ItemType Directory -Force $to | Out-Null
    Copy-Item "$root\target\$t\release\libclaude_phone.so" $to
}
if ($Apk) {
    $flutter = if (Get-Command flutter -ErrorAction SilentlyContinue) { 'flutter' } else { "$env:USERPROFILE\Tools\flutter\bin\flutter.bat" }
    Push-Location "$root\android"
    & $flutter build apk --release --target-platform $(if ($All) { 'android-arm64,android-x64' } else { 'android-arm64' })
    $code = $LASTEXITCODE
    Pop-Location
    exit $code
}
