# Builds claude-relay.exe for a server, with the C runtime in it. Gives its path.   pwsh -File tools/relay-build.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$before = $env:CARGO_ENCODED_RUSTFLAGS, $env:CARGO_TARGET_DIR
$env:CARGO_ENCODED_RUSTFLAGS = "-Ctarget-feature=+crt-static", "--remap-path-prefix=$env:USERPROFILE=home" -join [char]0x1f
$env:CARGO_TARGET_DIR = "$root\target\publish"
try { cargo build --release --locked --manifest-path "$root\Cargo.toml" -p claude-relay | Out-Host }
finally { $env:CARGO_ENCODED_RUSTFLAGS, $env:CARGO_TARGET_DIR = $before }
if ($LASTEXITCODE) { throw 'The build failed.' }
$exe = "$root\target\publish\release\claude-relay.exe"
$text = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($exe))
if ($text -match '(?i)vcruntime140') { throw 'The exe still needs the C runtime of the PC.' }
if ($text.Contains($env:USERPROFILE, 'OrdinalIgnoreCase')) { throw 'The exe names a folder of this PC.' }
$exe
