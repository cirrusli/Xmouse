[CmdletBinding()]
param(
    [ValidateRange(0, 2147483647)][int]$ProcessId = 0,
    [ValidateRange(1, 3600)][int]$Seconds = 300,
    [ValidateRange(1, 60)][int]$IntervalSeconds = 15
)

# Read the existing instance only. No new Xmouse, hooks, input or clipboard access.
$ErrorActionPreference = 'Stop'
$targets = @(Get-Process -Name Xmouse -ErrorAction SilentlyContinue |
    Where-Object { !$ProcessId -or $_.Id -eq $ProcessId })
if ($targets.Count -ne 1) {
    throw 'Expected exactly one running Xmouse. Use -ProcessId to select an instance.'
}
$target = $targets[0].Id
$cores = [Environment]::ProcessorCount
function Read-Sample {
    $row = Get-CimInstance -ClassName Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$target"
    if (!$row -or $row.Name -notmatch '^xmouse(#\d+)?$' -or !$row.ElapsedTime) {
        throw 'Xmouse stopped or performance counters are unavailable.'
    }
    return $row
}

$first = Read-Sample
$last = $first
$clock = [Diagnostics.Stopwatch]::StartNew()
$samples = @($first)
while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
    $remaining = $Seconds * 1000 - $clock.ElapsedMilliseconds
    Start-Sleep -Milliseconds ([Math]::Max(1L, [Math]::Min([long]$IntervalSeconds * 1000, $remaining)))
    $next = Read-Sample
    # ElapsedTime in the raw class is the process start timestamp, not its age.
    if ($next.ElapsedTime -ne $first.ElapsedTime -or
        $next.PercentProcessorTime -lt $last.PercentProcessorTime -or
        $next.Timestamp_Sys100NS -le $last.Timestamp_Sys100NS) {
        throw 'Counter reset or PID reuse; discard this run.'
    }
    $gap = ($next.Timestamp_Sys100NS - $last.Timestamp_Sys100NS) / 1e7
    if ($gap -gt $IntervalSeconds + 5) { throw 'Sampling interrupted (sleep or stall); repeat the run.' }
    $last = $next
    $samples += $last
}

# Both raw counters are cumulative 100 ns ticks. Normalize to total machine CPU.
$ticks = $last.Timestamp_Sys100NS - $first.Timestamp_Sys100NS
$cpu = 100.0 * ($last.PercentProcessorTime - $first.PercentProcessorTime) / $ticks / $cores
$result = [ordered]@{
    ProcessId = $target
    DurationSeconds = [Math]::Round($ticks / 1e7, 3)
    Samples = $samples.Count
    LogicalProcessors = $cores
    CpuPercent = [Math]::Round($cpu, 6)
    HandlesStart = $first.HandleCount
    HandlesEnd = $last.HandleCount
    ThreadsStart = $first.ThreadCount
    ThreadsEnd = $last.ThreadCount
}
foreach ($metric in 'PrivateBytes', 'WorkingSetPrivate', 'WorkingSet') {
    $stats = $samples | Measure-Object -Property $metric -Average -Maximum
    $result["${metric}AverageMiB"] = [Math]::Round($stats.Average / 1MB, 3)
    $result["${metric}PeakMiB"] = [Math]::Round($stats.Maximum / 1MB, 3)
}
[PSCustomObject]$result
