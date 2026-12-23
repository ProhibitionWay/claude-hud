# One-time setup after unzipping this template into a project folder.
# Run from anywhere:  powershell -ExecutionPolicy Bypass -File .claude\setup.ps1
# Safe to run again (each step skips itself if already done).
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot                  # <project>\.claude -> <project>
$utf8 = New-Object Text.UTF8Encoding $false       # write without BOM

# 1. Point the hooks at this folder.
$settings = Join-Path $PSScriptRoot 'settings.json'
$text = [IO.File]::ReadAllText($settings)
if ($text.Contains('__PROJECT_DIR__')) {
    $text = $text.Replace('__PROJECT_DIR__', ($root -replace '\\', '/'))
    [IO.File]::WriteAllText($settings, $text, $utf8)
    Write-Host "Hooks now point to $root"
} else { Write-Host 'Hook paths already set' }

# 2. Git: repo on main + local bare backup repo (remote "backup" = ./repo.git).
Push-Location $root
$ErrorActionPreference = 'Continue'
try {
    if (-not (Test-Path '.git')) { git init -b main | Out-Host; if ($LASTEXITCODE) { throw 'git init failed' } }
    if (-not (Test-Path 'repo.git')) { git init --bare repo.git | Out-Host; if ($LASTEXITCODE) { throw 'git init --bare failed' } }
    if ((git remote) -notcontains 'backup') { git remote add backup ./repo.git; Write-Host 'Remote backup -> ./repo.git' }

    # 3. .gitignore entries the rules rely on.
    $gi = Join-Path $root '.gitignore'
    $have = @(); if (Test-Path $gi) { $have = [IO.File]::ReadAllLines($gi) }
    $add = @('repo.git/', '.claude/settings.local.json') | Where-Object { $have -notcontains $_ }
    if ($add) { [IO.File]::AppendAllText($gi, (($add -join "`n") + "`n"), $utf8); Write-Host "Added to .gitignore: $($add -join ', ')" }
} finally { Pop-Location }

Write-Host ''
Write-Host 'Done. Next: fill in the Project section of CLAUDE.md and the top of HANDOFF.md, then start claude here.'
