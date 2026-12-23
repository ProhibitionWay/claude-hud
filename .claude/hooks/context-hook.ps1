# Context-size hook. Runs on PostToolUse and UserPromptSubmit.
# Context = input + cache_creation + cache_read tokens of the last main-session assistant message in the transcript.
# PostToolUse: past the trigger (default 150000, env CLAUDE_CTX_TRIGGER overrides), tells Claude to wrap up;
#   repeats every 10k more. UserPromptSubmit: adds "[Context: ~Nk of 400k used]".
# Never breaks a session: any error -> exit 0 with no output.
$ErrorActionPreference = 'Stop'
try {
    [Console]::InputEncoding = [Text.Encoding]::UTF8
    $data = [Console]::In.ReadToEnd() | ConvertFrom-Json
    if ($data.agent_id) { exit 0 }   # subagent tool call: skip
    $path = $data.transcript_path
    if (-not $path -or -not (Test-Path -LiteralPath $path)) { exit 0 }

    # Read only the tail of the transcript.
    $fs = [IO.File]::Open($path, 'Open', 'Read', 'ReadWrite')
    try {
        $len = $fs.Length; $take = [Math]::Min($len, 400KB)
        $null = $fs.Seek($len - $take, 'Begin')
        $buf = New-Object byte[] $take
        $read = 0; while ($read -lt $take) { $n = $fs.Read($buf, $read, $take - $read); if ($n -le 0) { break }; $read += $n }
    } finally { $fs.Dispose() }
    $lines = [Text.Encoding]::UTF8.GetString($buf, 0, $read) -split "`n"

    $ctx = $null
    for ($i = $lines.Count - 1; $i -ge 0; $i--) {
        $l = $lines[$i]
        if ($l -notlike '*"type":"assistant"*' -or $l -notlike '*"usage"*') { continue }
        try { $e = $l | ConvertFrom-Json } catch { continue }
        if ($e.isSidechain) { continue }
        $u = $e.message.usage
        if (-not $u) { continue }
        $c = [int64]$u.input_tokens + [int64]$u.cache_creation_input_tokens + [int64]$u.cache_read_input_tokens
        if ($c -gt 0) { $ctx = $c; break }
    }
    if (-not $ctx) { exit 0 }
    $k = [Math]::Round($ctx / 1000)
    $event = $data.hook_event_name

    if ($event -eq 'UserPromptSubmit') {
        $msg = "[Context: ~${k}k of 400k used]"
    } elseif ($event -eq 'PostToolUse') {
        $trigger = 150000
        if ($env:CLAUDE_CTX_TRIGGER) { $trigger = [int64]$env:CLAUDE_CTX_TRIGGER }
        if ($ctx -lt $trigger) { exit 0 }
        $step = [Math]::Floor(($ctx - $trigger) / 10000)   # 0 at the trigger, +1 per 10k more
        $stateDir = Join-Path $env:TEMP 'claude-ctx-hook'
        if (-not (Test-Path $stateDir)) { $null = New-Item -ItemType Directory $stateDir }
        $state = Join-Path $stateDir ("$($data.session_id).txt")
        $last = -1
        if (Test-Path $state) { $last = [int](Get-Content $state -Raw) }
        if ($step -le $last) { exit 0 }
        Set-Content -Path $state -Value $step
        $msg = "Context at ${k}k: finish the current step, then wrap up (HANDOFF.md, lessons, commit) and tell the owner to /clear."
    } else { exit 0 }

    $out = @{ hookSpecificOutput = @{ hookEventName = $event; additionalContext = $msg } } | ConvertTo-Json -Compress
    [Console]::Out.Write($out)
    exit 0
} catch { exit 0 }
