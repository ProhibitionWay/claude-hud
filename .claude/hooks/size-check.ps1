# SessionStart hook (startup|clear): doc size check (CLAUDE.md "Where rules and lessons go"). Windows PowerShell 5.1.
# Always prints one line of JSON: "[Cleanup first] ..." when a doc is over its limit (bytes) or has a line over
# 1500 characters, otherwise "[Cleanup check] ..." so a firing hook is visible. Logs each run to %TEMP%.
# Never breaks a session: any error -> exit 0.
try {
    $null = [Console]::In.ReadToEnd()                 # hook JSON from Claude Code (not needed here)
    $root = Split-Path (Split-Path $PSScriptRoot)     # <project>\.claude\hooks -> <project>
    Add-Content "$env:TEMP\session-start-cleanup.log" "$(Get-Date -Format s) fired in $root"
    $limits = [ordered]@{ 'CLAUDE.md' = 6144; 'HANDOFF.md' = 5120 }
    foreach ($r in Get-ChildItem (Join-Path $root '.claude\rules') -Filter *.md -Recurse -ErrorAction SilentlyContinue) {
        $limits[$r.FullName.Substring($root.Length + 1)] = 6144
    }
    $over = @()
    foreach ($f in $limits.Keys) {
        $p = Join-Path $root $f
        if (-not (Test-Path -LiteralPath $p)) { continue }
        $bytes = (Get-Item -LiteralPath $p).Length
        if ($bytes -gt $limits[$f]) { $over += "$f is $bytes bytes (limit $($limits[$f]))" }
        $n = 0
        foreach ($line in [IO.File]::ReadAllLines($p)) {
            $n++
            if ($line.Length -gt 1500) { $over += "$f line $n is $($line.Length) characters (make it bullets)" }
        }
    }
    if ($over.Count -gt 0) {
        $text = "[Cleanup first] Before the owner's request, clean up: " + ($over -join '; ') +
                ". Follow CLAUDE.md 'Where rules and lessons go' (move text word for word to docs/archive/YYYY-MM-DD.md, " +
                "check the git diff), commit, then do the request."
    } else {
        $text = "[Cleanup check] All watched docs are under their limits."
    }
    @{ hookSpecificOutput = @{ hookEventName = 'SessionStart'; additionalContext = $text } } |
        ConvertTo-Json -Depth 4 -Compress
} catch { }
exit 0
