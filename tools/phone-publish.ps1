# Puts the phone app on GitHub: its sources and the signed APK. See docs/PHONE.md, "Publish".
#   pwsh -File tools/phone-publish.ps1 [-DryRun] [-Taken]        -Taken: what others changed there is in this repository now
param([switch]$DryRun, [switch]$Taken)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$root = Split-Path $PSScriptRoot
$repo = 'ProhibitionWay/claude-hud-phone'
$key = 'e35392d4be294f8db38656aedc57e68b5dd4dfcd2ca88b93bea2188545459df6'
$parts = 'android', 'crates/claude-line', 'crates/claude-looks', 'crates/claude-phone', 'tools/phone.ps1', 'docs/PHONE.md'
function Invoke-Checked([scriptblock]$What) { & $What; if ($LASTEXITCODE) { throw "Failed: $What" } }

Set-Location $root
if (git status --porcelain -- $parts Cargo.toml Cargo.lock) { throw 'Commit first.' }
$version = [regex]::Match((Get-Content android/pubspec.yaml -Raw), '(?m)^version: (.+?)\+').Groups[1].Value
$tag = "v$version"
$from = git rev-parse --short HEAD

# Only for real phones, and with the one key.
Invoke-Checked { pwsh -File tools/phone.ps1 -Apk | Out-Host }
New-Item -ItemType Directory -Force target | Out-Null
$apk = "$root\target\claude-hud-phone-$tag.apk"
Copy-Item android/build/app/outputs/flutter-apk/app-release.apk $apk
$sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { "$env:LOCALAPPDATA\Android\Sdk" }
$certs = & "$sdk\build-tools\36.0.0\apksigner.bat" verify --print-certs $apk 2>$null
if (-not ($certs -match "SHA-256 digest: $key")) { throw 'The app is not signed with the key of the published one: nobody could update.' }

$out = "$root\target\phone-repo"
if (-not (Test-Path "$out\.git")) {
    New-Item -ItemType Directory -Force $out | Out-Null
    Invoke-Checked { git -C $out init -q -b main }
    Invoke-Checked { git -C $out remote add origin "https://github.com/$repo.git" }
}
foreach ($k in 'user.name', 'user.email') { Invoke-Checked { git -C $out config $k (git config $k) } }
git -C $out fetch -q origin --tags 2>$null
$there = git -C $out rev-parse -q --verify origin/main
if ($there) {
    if (-not $Taken -and (git -C $out log -1 --format=%B origin/main | Out-String) -notmatch 'From claude-hud [0-9a-f]+') {
        throw "Somebody has changed something in ${repo}: take it over first, then use -Taken."
    }
    if (git -C $out rev-parse -q --verify "refs/tags/$tag") { throw "$tag is published already." }
    Invoke-Checked { git -C $out checkout -q -B main origin/main }
}
Get-ChildItem $out -Force | Where-Object Name -NotIn '.git', 'target' | Remove-Item -Recurse -Force
Invoke-Checked { git archive -o target/phone-repo.tar HEAD $parts }
Invoke-Checked { & "$env:SystemRoot\System32\tar.exe" -xf target/phone-repo.tar -C $out }
Move-Item "$out\android\README.md" "$out\README.md"
"target/`n*.log" | Set-Content "$out\.gitignore"
$members = 'members = ["crates/claude-line", "crates/claude-looks", "crates/claude-phone"]'
(Get-Content Cargo.toml -Raw) -replace '(?m)^members = .*$', $members -replace '(?m)^default-members = .*\r?\n', '' | Set-Content "$out\Cargo.toml" -NoNewline
Copy-Item Cargo.lock $out
# Takes the packages out of it that only Claude HUD needs.
Invoke-Checked { cargo metadata --offline --format-version 1 --manifest-path "$out\Cargo.toml" | Out-Null }

$mine = "$([regex]::Escape($env:USERNAME))\b|$([regex]::Escape($env:COMPUTERNAME))|@(gmail|outlook|hotmail)\."
Invoke-Checked { git -C $out add -A }
$found = git -C $out grep --cached -nIiE "\b($mine)"
if ($found) { $found; throw 'There is something private in it.' }
Invoke-Checked { cargo test -q --manifest-path "$out\Cargo.toml" | Out-Host }
"checked: $apk ($([math]::Round((Get-Item $apk).Length / 1MB, 1)) MB), sources in $out"
if ($DryRun) { exit 0 }

Invoke-Checked { git -C $out commit -q -m "$tag`n`nFrom claude-hud $from" }
Invoke-Checked { git -C $out tag $tag }
Invoke-Checked { git -C $out push -q origin main $tag }
$notes = "$root\target\phone-notes.md"
@"
**To install:** download ``claude-hud-phone-$tag.apk`` on the phone (Android 9 or newer, 64-bit) and open it. The steps are in the
[README](https://github.com/$repo#install). Claude HUD v0.84.0 or newer has to be open on the PC; pictures need v0.90.0.
"@ | Set-Content $notes
Invoke-Checked { gh release create $tag $apk --repo $repo --verify-tag --title "Claude HUD for Android $tag" --notes-file $notes }
