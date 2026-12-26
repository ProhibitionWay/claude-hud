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

$exe = & "$PSScriptRoot\build.ps1"
"built: $exe ($([math]::Round((Get-Item $exe).Length / 1MB, 1)) MB)"
if ($DryRun) { exit 0 }

$before = $published | Select-Object -First 1
if (-not $before) { $before = git describe --tags --abbrev=0 "$tag^" }
$news = git log --reverse --format='- %s' "$before..$tag" | Where-Object { $_ -match '^- v\d' }
$notes = Join-Path 'target/publish' 'notes.md'
@"
$($news -join "`n")

**To use it:** download ``claude-hud.exe`` and start it; there is nothing to install. It needs 64-bit Windows and
[Claude Code](https://code.claude.com/docs/en/setup). Is that not there yet, the app helps to install it and to sign in.
The exe is not signed, so Windows may warn at the first start: "More info", then "Run anyway".
"@ | Set-Content $notes
gh release create $tag $exe --verify-tag --title "Claude HUD $tag" --notes-file $notes
if ($LASTEXITCODE) { throw 'Publishing failed.' }
