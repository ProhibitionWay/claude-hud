# Builds the exe as it is published and checks it. Gives its path.   pwsh -File tools/build.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?m)^version = "(.+?)"').Groups[1].Value
# The C runtime inside the exe: not every PC has VCRUNTIME140.dll. And no folder names of this PC in it.
# A folder of its own: the exe in target/release may be running.
$before = $env:CARGO_ENCODED_RUSTFLAGS, $env:CARGO_TARGET_DIR
$env:CARGO_ENCODED_RUSTFLAGS = "-Ctarget-feature=+crt-static", "--remap-path-prefix=$env:USERPROFILE=home" -join [char]0x1f
$env:CARGO_TARGET_DIR = "$root\target\publish"
try { cargo build --release --locked --manifest-path "$root\Cargo.toml" -p claude-hud --bin claude-hud | Out-Host }
finally { $env:CARGO_ENCODED_RUSTFLAGS, $env:CARGO_TARGET_DIR = $before }
if ($LASTEXITCODE) { throw 'The build failed.' }

$exe = "$root\target\publish\release\claude-hud.exe"
$text = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($exe))
if ($text -match '(?i)vcruntime140') { throw 'The exe still needs the C runtime of the PC.' }
if ($text.Contains($env:USERPROFILE, 'OrdinalIgnoreCase')) { throw 'The exe names a folder of this PC.' }
$has = (Get-Item $exe).VersionInfo.ProductVersion
if ($has -notlike "$version*") { throw "The exe says version $has, not $version." }
$exe
