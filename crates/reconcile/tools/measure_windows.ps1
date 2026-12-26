# Measure a local CLI against an existing generate_large fixture.
param(
    [Parameter(Mandatory = $true)][string]$Binary,
    [Parameter(Mandatory = $true)][string]$Inputs,
    [Parameter(Mandatory = $true)][string]$Scratch,
    [ValidateRange(1, 1000)][int]$Units = 1000
)

$ErrorActionPreference = 'Stop'
$dir = (Resolve-Path -LiteralPath $Scratch).Path
$left = Get-Item -LiteralPath (Join-Path $Inputs 'before.csv')
$right = Get-Item -LiteralPath (Join-Path $Inputs 'after.csv')
if (Get-ChildItem -LiteralPath $dir -Force) { throw 'Use a dedicated empty scratch directory.' }
if ($left.Length -ne (8000000L * $Units + 150) -or $right.Length -ne (9500000L * $Units + 150)) {
    throw 'Unexpected sample size.'
}
$leftTime = $left.LastWriteTimeUtc
$rightTime = $right.LastWriteTimeUtc

$process = [Diagnostics.Process]::new()
$process.StartInfo.FileName = (Resolve-Path -LiteralPath $Binary).Path
$process.StartInfo.Arguments = 'compare "{0}" "{1}" -k store -k day -k region -k batch -k slot --temp-dir "{2}" --json' -f $left.FullName, $right.FullName, $dir
$process.StartInfo.UseShellExecute = $false
$process.StartInfo.RedirectStandardOutput = $true
$process.StartInfo.RedirectStandardError = $true
$process.StartInfo.CreateNoWindow = $true
$peakMemory = 0L
$peakTemp = 0L
$samples = 0
$clock = [Diagnostics.Stopwatch]::StartNew()
try {
    if (!$process.Start()) { throw 'Could not start RowLens.' }
    $errors = $process.StandardError.ReadToEndAsync()
    while (!$process.WaitForExit(150)) {
        $process.Refresh()
        if ($process.HasExited) { break }
        $peakMemory = [Math]::Max($peakMemory, $process.PeakWorkingSet64)
        try {
            $sum = 0L
            foreach ($name in [IO.Directory]::EnumerateFiles($dir, '*', [IO.SearchOption]::AllDirectories)) {
                $sum += ([IO.FileInfo]::new($name)).Length
            }
            $peakTemp = [Math]::Max($peakTemp, $sum)
            $samples++
        } catch [IO.IOException] {
            # A completed run can disappear between enumeration and stat.
        }
    }
    $clock.Stop()
    if ($process.ExitCode -ne 0) { throw "RowLens exited with $($process.ExitCode). $($errors.Result)" }
    $result = $process.StandardOutput.ReadToEnd() | ConvertFrom-Json
    if ($result.left_rows -ne (35000 * $Units) -or $result.right_rows -ne (41000 * $Units) -or
        $result.added -ne (6000 * $Units) -or $result.changed -ne (350 * $Units) -or
        $result.unchanged -ne (34650 * $Units) -or $result.removed -ne 0 -or
        $result.conflicts -ne 0) { throw 'Unexpected summary.' }
    if (Get-ChildItem -LiteralPath $dir -Force) { throw 'Temporary files remain.' }
    $left.Refresh()
    $right.Refresh()
    if ($left.LastWriteTimeUtc -ne $leftTime -or $right.LastWriteTimeUtc -ne $rightTime) {
        throw 'An input changed during measurement.'
    }
    if ($peakMemory -eq 0) { $peakMemory = $null }
    if ($samples -eq 0) { $peakTemp = $null }
    [ordered]@{
        seconds = $clock.Elapsed.TotalSeconds
        cpu_seconds = $process.TotalProcessorTime.TotalSeconds
        peak_working_set_bytes = $peakMemory
        sampled_scratch_bytes = $peakTemp
        samples = $samples
        summary = $result
    } | ConvertTo-Json -Compress
} finally {
    $process.Dispose()
}
