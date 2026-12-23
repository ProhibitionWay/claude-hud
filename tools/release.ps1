# Builds the exe of the present version and puts it on the Releases page of GitHub. Push the version's tag first.
#   pwsh -File tools/release.ps1            (-DryRun only builds and checks it)
param([switch]$DryRun)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)
$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "(.+?)"').Groups[1].Value
$tag = "v$version"

git rev-parse -q --verify "refs/tags/$tag" | Out-Null
if ($LASTEXITCODE) { throw "There is no tag $tag yet." }
$changed = @(git diff --name-only $tag -- crates Cargo.toml Cargo.lock) + @(git ls-files --others --exclude-standard -- crates)
if ($changed) { throw "The code is not that of ${tag}: $($changed -join ', ')" }
if (-not $DryRun) {
  $there = git ls-remote origin "refs/tags/$tag" "refs/tags/$tag^{}"
  if ($LASTEXITCODE) { throw 'GitHub does not answer.' }
  if (-not ($there -match (git rev-parse "$tag^{commit}"))) { throw "GitHub does not have this ${tag}: push it first." }
  $published = @(gh release list --limit 100 --json tagName --jq '.[].tagName')
  if ($LASTEXITCODE) { throw 'The releases could not be read.' }
  if ($published -contains $tag) { throw "$tag is published already." }
}

# The C runtime inside the exe: not every PC has VCRUNTIME140.dll. And no folder names of this PC in it.
# A folder of its own: the exe in target/release may be running.
$env:CARGO_ENCODED_RUSTFLAGS = "-Ctarget-feature=+crt-static", "--remap-path-prefix=$env:USERPROFILE=home" -join [char]0x1f
$env:CARGO_TARGET_DIR = 'target/publish'
cargo build --release --locked -p claude-hud --bin claude-hud
if ($LASTEXITCODE) { throw 'The build failed, nothing was published.' }

$exe = (Resolve-Path 'target/publish/release/claude-hud.exe').Path
$text = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($exe))
if ($text -match '(?i)vcruntime140') { throw 'The exe still needs the C runtime of the PC.' }
if ($text.Contains($env:USERPROFILE, 'OrdinalIgnoreCase')) { throw 'The exe names a folder of this PC.' }
$has = (Get-Item $exe).VersionInfo.ProductVersion
if ($has -notlike "$version*") { throw "The exe says version $has, not $version." }
"built: $exe ($([math]::Round((Get-Item $exe).Length / 1MB, 1)) MB, $has)"
if ($DryRun) { exit 0 }

$before = $published | Select-Object -First 1
if (-not $before) { $before = git describe --tags --abbrev=0 "$tag^" }
$news = git log --reverse --format='- %s' "$before..$tag" | Where-Object { $_ -match '^- v\d' }
$notes = Join-Path 'target/publish' 'notes.md'
@"
$($news -join "`n")

**To use it:** download ``claude-hud.exe`` and start it; there is nothing to install. It needs 64-bit Windows and
[Claude Code](https://code.claude.com/docs/en/setup), installed with its native installer and signed in.
The exe is not signed, so Windows may warn at the first start: "More info", then "Run anyway".
"@ | Set-Content $notes
gh release create $tag $exe --verify-tag --title "Claude HUD $tag" --notes-file $notes
if ($LASTEXITCODE) { throw 'Publishing failed.' }
