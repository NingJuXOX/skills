#Requires -Version 7.5
<#
.SYNOPSIS
    Run a reviewed sequence against a fresh WinUIPilot test process, or compare two PNGs.
    Uses the verified bundled x64 engine unless -Engine or WIN_UI_PILOT_BIN selects a custom build.
#>
[CmdletBinding(DefaultParameterSetName='Control', PositionalBinding=$false)]
param(
    [Parameter(Mandatory, ParameterSetName='Control')][string]$Exe,
    [Parameter(ParameterSetName='Control')][string[]]$Arguments = @(),
    [Parameter(ParameterSetName='Control')][string]$Steps = '[{"cmd":"uia","max_depth":4},{"cmd":"snap"}]',
    [Parameter(ParameterSetName='Control')][ValidateRange(0,30000)][int]$WaitMs = 600,
    [Parameter(Mandatory, ParameterSetName='Diff')][string]$Baseline,
    [Parameter(Mandatory, ParameterSetName='Diff')][string]$Current,
    [string]$Engine = $env:WIN_UI_PILOT_BIN,
    [string]$OutDir = (Join-Path ([IO.Path]::GetTempPath()) 'win-ui-pilot'),
    [switch]$Preview
)

$ErrorActionPreference = 'Stop'
$utf8 = [Text.UTF8Encoding]::new($false)
$control = $PSCmdlet.ParameterSetName -eq 'Control'
$work = $ExecutionContext.SessionState.Path.CurrentFileSystemLocation.Path
$run = [IO.Path]::Combine([IO.Path]::GetFullPath($OutDir, $work), [guid]::NewGuid().ToString('N'))

function Resolve-PilotFile([string]$Name, [string]$Suffix) {
    $item = Get-Item -LiteralPath $Name -Force
    if ($item -isnot [IO.FileInfo] -or $item.Extension -ne $Suffix) { throw "Expected a $Suffix file: $Name" }
    return $item.FullName
}

# A step can send one session command, never change the target, output path or shell.
function Get-PilotSteps([string]$Json) {
    $items = ConvertFrom-Json -InputObject $Json -AsHashtable -NoEnumerate -DateKind String
    if ($items -isnot [array] -or $items.Count -notin (1..100)) { throw 'Expected a JSON array of 1-100 commands.' }
    $fields = @{
        info=''; uia='max_depth'; snap=''; wait='ms'; move='x y unit'
        click='x y unit uia button double filmstrip'; wheel='x y unit delta filmstrip'
        key='key modifiers filmstrip'; text='text'; resize='w h unit'
        filmstrip='duration_ms interval_ms hitch_threshold_ms max_tiles tile_max_width'
    }
    $n = 0
    foreach ($step in $items) {
        $n++
        if ($step -isnot [Collections.IDictionary] -or $step.cmd -isnot [string] -or $step.cmd -cnotin $fields.Keys) {
            throw "Unknown command at step $n."
        }
        $cmd = $step.cmd
        $allowed = @('cmd') + $fields[$cmd].Split(' ')
        foreach ($k in $step.Keys) {
            if ($k -cnotin $allowed -or !$k) { throw "Unexpected field '$k' at step $n." }
        }
        if ($cmd -eq 'click' -and $step.Contains('uia')) {
            $selector = $step.uia
            if ($selector -isnot [Collections.IDictionary] -or $step.Contains('x') -or $step.Contains('y') -or $step.Contains('unit')) {
                throw "Use either uia or coordinates at step $n."
            }
            $named = $false
            foreach ($k in $selector.Keys) {
                if ($k -ceq 'index') { continue }
                if ($k -cnotin 'name','name_contains','automation_id','control_type' -or
                    $selector[$k] -isnot [string] -or !$selector[$k].Trim()) { throw "Invalid UIA selector at step $n." }
                $named = $true
            }
            if (!$named) { throw "Empty UIA selector at step $n." }
        } elseif ($cmd -in 'click','wheel','move') {
            foreach ($axis in 'x','y') {
                $v = $step[$axis]
                if ($v -isnot [long] -and $v -isnot [double] -and $v -isnot [int]) { throw "Missing or invalid $axis at step $n." }
                if ($v -lt 0 -or ($step.unit -eq 'relative' -and $v -gt 1)) { throw "Coordinate out of range at step $n." }
            }
        }
        if ($step.Contains('unit') -and $step.unit -cnotin 'physical','logical','relative') { throw "Invalid unit at step $n." }
        if ($cmd -eq 'wait' -and ($step.ms -isnot [long] -and $step.ms -isnot [int] -or $step.ms -lt 0 -or $step.ms -gt 30000)) {
            throw "Expected wait of 0-30000 ms at step $n."
        }
        if (($cmd -eq 'text' -and $step.text -isnot [string]) -or
            ($cmd -eq 'key' -and ($step.key -isnot [string] -or !$step.key.Trim())) -or
            ($cmd -eq 'wheel' -and !$step.delta) -or
            ($cmd -eq 'resize' -and (!$step.w -or !$step.h))) { throw "Missing argument for $cmd at step $n." }
        if ($cmd -eq 'filmstrip' -or $step.Contains('filmstrip')) {
            $film = if ($cmd -eq 'filmstrip') { $step } else { $step.filmstrip }
            if ($film -isnot [Collections.IDictionary]) { throw "Invalid filmstrip at step $n." }
            $duration = $film.duration_ms ?? 450
            $interval = $film.interval_ms ?? 20
            if ($interval -lt 1 -or $duration -lt 0 -or $duration -gt 10000 -or $duration / $interval -gt 120) {
                throw "Keep sampling within 10 seconds and 120 intervals at step $n."
            }
        }
        if ($cmd -eq 'snap') { $step.out = "step-$n.png" }
        if ($cmd -eq 'filmstrip') { $step.out = "strip-$n.png" }
        if ($cmd -in 'click','wheel','key') { $step.id = "action-$n" }
        $step
    }
}

if ($control) {
    $target = Resolve-PilotFile $Exe '.exe'
    $plan = @(Get-PilotSteps $Steps)
} else {
    $Baseline = Resolve-PilotFile $Baseline '.png'
    $Current = Resolve-PilotFile $Current '.png'
}
if ($Preview) {
    if ($control) {
        [ordered]@{preview=$true; exe=$target; args=$Arguments; wait_ms=$WaitMs; steps=$plan} | ConvertTo-Json -Depth 24
    } else {
        [ordered]@{preview=$true; baseline=$Baseline; current=$Current} | ConvertTo-Json
    }
    return
}
if (!$IsWindows) { throw 'WinUIPilot requires Windows.' }
if (!$Engine) {
    $Engine = Join-Path (Split-Path -Parent $PSScriptRoot) 'bin\win-ui-pilot.exe'
    $expected = '1CE674B6EBDFD9DA94ED20803405B3D211B3FC1444149E67C3A2F7C8EE485BBD'
    if (![IO.File]::Exists($Engine)) {
        throw 'Missing bin\win-ui-pilot.exe. Install the complete win-ui-pilot skill or set -Engine to a trusted build.'
    }
    if ((Get-FileHash -LiteralPath $Engine -Algorithm SHA256).Hash -ne $expected) {
        throw 'Bundled WinUIPilot SHA-256 mismatch. Reinstall the complete skill from the same release.'
    }
} elseif (![IO.Path]::IsPathFullyQualified($Engine)) {
    throw 'Specify a trusted absolute path to win-ui-pilot.exe via -Engine or WIN_UI_PILOT_BIN.'
}
$binary = Resolve-PilotFile $Engine '.exe'
if ([IO.Path]::GetFileName($binary) -ne 'win-ui-pilot.exe') { throw 'Expected win-ui-pilot.exe.' }

$start = [Diagnostics.ProcessStartInfo]::new($binary)
$start.UseShellExecute = $false
$start.WorkingDirectory = $work
$start.CreateNoWindow = $true
$start.RedirectStandardError = $true
$start.RedirectStandardOutput = $true
$start.StandardOutputEncoding = $utf8
$start.StandardErrorEncoding = $utf8
if ($control) {
    $start.RedirectStandardInput = $true
    $start.StandardInputEncoding = $utf8
    foreach ($arg in 'session','--exe',$target,'--out-dir',$run,'--initial-wait-ms',"$WaitMs") { $start.ArgumentList.Add($arg) }
    foreach ($arg in $Arguments) { $start.ArgumentList.Add("--arg=$arg") }
} else {
    $overlay = Join-Path $run 'overlay.png'
    $triptych = Join-Path $run 'triptych.png'
    foreach ($arg in 'diff','--baseline',$Baseline,'--current',$Current,'--overlay-out',$overlay,'--triptych-out',$triptych) {
        $start.ArgumentList.Add($arg)
    }
}

function Read-PilotReply {
    $line = $proc.StandardOutput.ReadLineAsync().WaitAsync([TimeSpan]::FromSeconds(60)).GetAwaiter().GetResult()
    if (!$line) {
        if ($proc.WaitForExit(2000)) { throw "WinUIPilot ended without a reply. $($errors.GetAwaiter().GetResult())" }
        throw 'WinUIPilot closed its output stream.'
    }
    $line | ConvertFrom-Json -DateKind String
}

[void][IO.Directory]::CreateDirectory($run)
$proc = [Diagnostics.Process]::Start($start)
$errors = $proc.StandardError.ReadToEndAsync()
try {
    if ($control) {
        $ready = Read-PilotReply
        if (!$ready.ok -or $ready.event -ne 'ready' -or !$ready.window.offscreen -or $ready.focus_stolen) {
            throw 'No off-screen session ready, or focus changed. Stopping before input.'
        }
        $results = [Collections.Generic.List[object]]::new()
        $stop = $null
        foreach ($step in $plan) {
            if ($step.cmd -in 'click','move','key','wheel','text','resize') {
                $proc.StandardInput.WriteLine('{"cmd":"info"}')
                $state = Read-PilotReply
                if (!$state.ok -or $state.focus_stolen -or !$state.window.offscreen -or $state.window.pid -ne $ready.window.pid) {
                    $stop = 'Window, PID or focus changed. Input cancelled.'
                    break
                }
            }
            $proc.StandardInput.WriteLine(($step | ConvertTo-Json -Compress -Depth 24))
            $reply = Read-PilotReply
            $results.Add([ordered]@{cmd=$step.cmd; result=$reply})
            if (!$reply.ok -or $reply.focus_stolen -or $reply.blank.is_blank -or $reply.status -in 'blank','error') {
                $stop = "Stopped at step $($results.Count). Check the response and captured files."
                break
            }
        }
        $proc.StandardInput.WriteLine('{"cmd":"info"}')
        $last = Read-PilotReply
        $proc.StandardInput.WriteLine('{"cmd":"close"}')
        $closed = Read-PilotReply
        $proc.StandardInput.Close()
        if (!$last.ok -or $last.focus_stolen -or !$closed.ok) { $stop = 'Check final focus and session closure.' }
        $report = [ordered]@{completed=(!$stop); artifacts_dir=$run; start=$ready; steps=$results; end=$last; error=$stop}
    } else {
        $report = [ordered]@{diff=(Read-PilotReply); overlay=$overlay; triptych=$triptych}
    }
    if (!$proc.WaitForExit(5000)) { throw 'WinUIPilot did not exit after the request.' }
    if ($proc.ExitCode) { throw $errors.GetAwaiter().GetResult() }
    $json = $report | ConvertTo-Json -Depth 40
    [IO.File]::WriteAllText((Join-Path $run 'report.json'), $json, $utf8)
    $json
    if ($control -and $stop) { throw "$stop $run" }
} finally {
    # EOF closes the owned session even after a parsing or transport failure.
    if (!$proc.HasExited) {
        if ($control) { try { $proc.StandardInput.Close() } catch {} }
        if (!$proc.WaitForExit(5000)) { $proc.Kill($true) }
    }
    $proc.Dispose()
}
