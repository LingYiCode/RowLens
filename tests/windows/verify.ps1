# Invoked only by windows-installer.ps1 in a new, temporary local profile.
param([Parameter(Mandatory)][string]$ExpectedSid, [switch]$LifecycleOnly)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$local = [Environment]::GetFolderPath('LocalApplicationData')
if ($identity.User.Value -ne $ExpectedSid -or $identity.Name -notmatch '\\rltest_[0-9a-f]{10}$' -or
    $identity.Groups.Value -contains 'S-1-5-32-544' -or !$local -or
    $local -notlike "*\$($identity.Name.Split('\')[-1])*\AppData\Local") {
    throw 'The test process must have its own fresh profile and no Administrators SID.'
}
Write-Output 'Verified the disposable standard account token and private profile.'
$setup = "$PSScriptRoot\Setup.exe"
$previous = "$PSScriptRoot\Earlier.exe"
$reference = @(Get-ChildItem -LiteralPath "$PSScriptRoot\zip" -Recurse -File)
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\RowLens'
$default = "$local\Programs\RowLens"
$custom = "$local\行鉴 验收\自选 安装目录"
$menu = [Environment]::GetFolderPath('Programs','DoNotVerify') + '\行鉴 RowLens.lnk'
$desktop = [Environment]::GetFolderPath('DesktopDirectory','DoNotVerify') + '\行鉴 RowLens.lnk'
$bad = "$local\invalid.tmp"
$good = "$local\Temp"
$prefs = "$local\RowLens\preferences.json"
if ($reference.Count -ne 7 -or (Test-Path $key) -or (Test-Path $prefs) -or (Test-Path $default)) {
    throw 'Expected a clean profile and the seven original distribution files.'
}
[IO.Directory]::CreateDirectory($good) | Out-Null
[IO.Directory]::CreateDirectory("$local\RowLens") | Out-Null
[IO.Directory]::CreateDirectory($custom) | Out-Null
[IO.File]::WriteAllText($bad, 'a file, not a directory')
[IO.File]::WriteAllText($prefs, '{"appearance":"system","reduce_motion":null,"guide_seen":true}')
$preferenceHash = (Get-FileHash -LiteralPath $prefs).Hash

function Invoke-Checked([string]$Exe, [string[]]$Options, [string]$Tmp = $bad, [string]$Temp = $bad,
                        [int]$Code = 0, [switch]$CancelDialog) {
    $info = [Diagnostics.ProcessStartInfo]::new($Exe)
    $info.UseShellExecute = $false
    $info.WorkingDirectory = $local
    $info.Environment['TMP'] = $Tmp
    $info.Environment['TEMP'] = $Temp
    $info.Environment['GPUI_ALLOW_SW_RENDERER'] = '1'
    $uninstall = $Exe -like '*\RowLens-Uninstall.exe' -and $Options.Count -eq 1 -and $Options[0] -eq '--quiet'
    if ($uninstall) {
        $info.Environment['ROWLENS_TEST_UNINSTALL_RESULT'] = '1'
        $imageHash = (Get-FileHash -LiteralPath $Exe).Hash
    }
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    foreach ($option in $Options) { $info.ArgumentList.Add($option) }
    $child = [Diagnostics.Process]::Start($info)
    $stdout = $child.StandardOutput.ReadToEndAsync()
    $stderr = $child.StandardError.ReadToEndAsync()
    if ($CancelDialog) {
        for ($i = 0; !$child.HasExited -and $child.MainWindowHandle -eq [IntPtr]::Zero -and $i -lt 150; $i++) {
            Start-Sleep -Milliseconds 100
            $child.Refresh()
        }
        if (!$child.CloseMainWindow()) {
            if (!$child.HasExited) { $child.Kill() }
            throw 'Could not cancel our own confirmation dialog.'
        }
    }
    if (!$child.WaitForExit(100000)) {
        $child.Kill($true)
        throw "Timeout in $([IO.Path]::GetFileName($Exe))."
    }
    $actual = $child.ExitCode
    if ($uninstall) {
        if ($actual -ne 0 -or $stderr.Result -notmatch 'RowLens worker ([a-f0-9]{32})') {
            throw "Uninstall dispatch failed ($actual)."
        }
        $work = Join-Path $good ('RowLens-Uninstall-' + $Matches[1])
        if (!(Test-Path -LiteralPath "$work\RowLens-Uninstall.exe" -PathType Leaf)) {
            throw 'Missing registered uninstall worker copy.'
        }
        if ((Get-FileHash -LiteralPath "$work\RowLens-Uninstall.exe").Hash -ne $imageHash) {
            throw 'Uninstall worker hash differs from the registered original.'
        }
        for ($i = 0; !(Test-Path -LiteralPath "$work\status") -and $i -lt 400; $i++) {
            Start-Sleep -Milliseconds 100
        }
        if (!(Test-Path -LiteralPath "$work\status")) { throw 'Verified uninstall worker has not finished.' }
        $status = [IO.File]::ReadAllText("$work\status")
        if ($status -notmatch '^(\d+) (handoff|remove|complete) ([0-9A-F]{8})$') { throw 'Invalid worker response.' }
        $actual = [int]$Matches[1]
        $stage = if ($Code -eq 0) { 'complete' } else { 'remove' }
        if ($Matches[2] -ne $stage -or $actual -ne $Code) {
            throw "Uninstall worker expected $stage, got $status."
        }
    }
    if ($actual -ne $Code) {
        $detail = ($stderr.Result -split '\r?\n' | Where-Object { $_ -match '^RowLens [A-Za-z ]+ error [0-9A-F]{8}$' }) -join ' '
        throw "$([IO.Path]::GetFileName($Exe)) ended with $actual, expected $Code. $detail"
    }
    if ((Get-FileHash -LiteralPath $prefs).Hash -ne $preferenceHash -or
        [IO.File]::ReadAllText($bad) -ne 'a file, not a directory' -or
        (Get-ChildItem -LiteralPath $local -Filter 'RowLens-Setup-*' -Force)) {
        throw 'The application left installer files or modified existing user data.'
    }
    if ($Exe -like '*\rowlens.exe') {
        $expected = '{"left_rows":22,"right_rows":24,"added":3,"removed":2,"changed":6,"conflicts":3,"unchanged":13}'
        if ($stdout.Result.Trim() -ne $expected) { throw 'Installed CLI returned different demo totals.' }
    }
    if ($Exe -like '*\rowlens-desktop.exe' -and
        !$stderr.Result.Contains('Interactive guide: 6 visible targets, price comparison and replay verified')) {
        throw 'The installed desktop did not complete its first-run guide smoke test.'
    }
}

function Read-Link([string]$Path, [string]$Kind) {
    if (!(Test-Path -LiteralPath $Path -PathType Leaf)) { throw "$Kind shortcut is missing." }
    # Read independently of the installer's IShellLinkW implementation.
    $shell = New-Object -ComObject Shell.Application
    $folder = $shell.NameSpace([IO.Path]::GetDirectoryName($Path))
    if (!$folder) { throw "Cannot locate the $Kind shell folder." }
    $item = $folder.ParseName([IO.Path]::GetFileName($Path))
    if (!$item) { throw "Cannot resolve the $Kind Unicode shortcut name." }
    return $item.GetLink
}

function Confirm-Installed([string]$Target, [bool]$HasDesktop) {
    $installed = Get-ItemProperty -LiteralPath $key
    $remove = "$Target\RowLens-Uninstall.exe"
    if ($installed.DisplayName -ne '行鉴 RowLens' -or $installed.InstallLocation -ne $Target -or
        $installed.UninstallString -ne ('"' + $remove + '"') -or
        $installed.QuietUninstallString -ne ('"' + $remove + '" --quiet') -or
        !(Test-Path -LiteralPath $remove) -or (Test-Path $desktop) -ne $HasDesktop) {
        throw 'Invalid per-user registration or desktop selection.'
    }
    foreach ($link in $menu,$desktop) {
        if ($link -eq $desktop -and !$HasDesktop) { continue }
        $kind = if ($link -eq $desktop) { 'Desktop' } else { 'Start menu' }
        $shortcut = Read-Link $link $kind
        if (!$shortcut.Path) { throw "$kind shortcut has an empty target." }
        if ($shortcut.Arguments) { throw "$kind shortcut has unexpected arguments." }
        if ($shortcut.Path -ne "$Target\rowlens-desktop.exe") {
            $exists = Test-Path -LiteralPath $shortcut.Path -PathType Leaf
            $basename = [IO.Path]::GetFileName($shortcut.Path) -eq 'rowlens-desktop.exe'
            throw "$kind target differs from the installed path. Exists=$exists, expected name=$basename."
        }
    }
    foreach ($file in $reference) {
        if ((Get-FileHash -LiteralPath "$Target\$($file.Name)").Hash -ne (Get-FileHash -LiteralPath $file.FullName).Hash) {
            throw "ZIP and installed bytes differ for $($file.Name)."
        }
    }
    if (Get-ChildItem -LiteralPath $Target -Force | Where-Object { $_.Name -match '^\.RowLens-|\.bak$' }) {
        throw 'Install transaction left temporary files.'
    }
    return $installed.DisplayVersion
}

function Remove-TestProduct([string]$Target) {
    $remove = "$Target\RowLens-Uninstall.exe"
    Invoke-Checked $remove @('--quiet')
    if ((Test-Path $menu) -or (Test-Path $desktop) -or (Test-Path $key) -or (Test-Path $remove)) {
        throw 'Uninstall left registered application data or links.'
    }
    foreach ($file in $reference) {
        if (Test-Path -LiteralPath "$Target\$($file.Name)") { throw 'An installed file was not removed.' }
    }
}

function Confirm-DesktopLaunch([string]$Target) {
    # Invoke the same hash-checked action used by the wizard's Finish button.
    # Only the returned process can receive the close request.
    $env:GPUI_ALLOW_SW_RENDERER = '1'
    $type = [Reflection.Assembly]::LoadFrom($setup).GetType('Install', $true)
    $open = $type.GetMethod('OpenDesktop', [Reflection.BindingFlags]'NonPublic,Static')
    $app = $open.Invoke($null, [object[]]@($Target.ToString()))
    try {
        for ($i = 0; !$app.HasExited -and $app.MainWindowHandle -eq [IntPtr]::Zero -and $i -lt 150; $i++) {
            Start-Sleep -Milliseconds 100
            $app.Refresh()
        }
        if ($app.HasExited -or $app.MainModule.FileName -ne "$Target\rowlens-desktop.exe" -or
            !$app.CloseMainWindow() -or !$app.WaitForExit(20000)) {
            throw 'The setup completion action did not open and close the installed RowLens window.'
        }
    } finally {
        if (!$app.HasExited) { $app.Kill() }
        $app.Dispose()
    }
}

$collision = "$custom\README.md"
[IO.File]::WriteAllText($collision, 'unrelated file')
Invoke-Checked $setup @('--quiet','--dir',$custom) -Code 1603
Invoke-Checked $setup @('--quiet','--dir',"$env:SystemRoot\RowLens") -Code 1603
if ((Test-Path $key) -or [IO.File]::ReadAllText($collision) -ne 'unrelated file') { throw 'Collision handling failed.' }
[IO.File]::Delete($collision)
Write-Output 'Rejected protected paths and existing files without changing them.'

Invoke-Checked $previous @('--quiet','--desktop') -Tmp $good
$first = Confirm-Installed $default $true
Write-Output 'Installed the previous version with Start and Desktop links.'
foreach ($file in 'samples.csv','rules.rowlens.json','keep.txt') {
    [IO.File]::WriteAllText("$default\$file", "preserve $file")
}
$original = [IO.File]::ReadAllBytes($desktop)
$replacement = Read-Link $desktop 'Desktop'
$replacement.Path = "$default\keep.txt"
$replacement.Save()
$replacementHash = (Get-FileHash -LiteralPath $desktop).Hash
Invoke-Checked $setup @('--quiet') -Code 1603
if ((Get-FileHash -LiteralPath $desktop).Hash -ne $replacementHash -or
    (Get-ItemPropertyValue $key DisplayVersion) -ne $first) { throw 'Upgrade overwrote an unrelated shortcut.' }
[IO.File]::WriteAllBytes($desktop, $original)
$lock = [IO.File]::OpenRead("$default\RowLens-Uninstall.exe")
try {
    Invoke-Checked $setup @('--quiet') -Code 1603
    if ((Confirm-Installed $default $true) -ne $first) { throw 'Failed upgrade lost the original installation.' }
} finally { $lock.Dispose() }
Write-Output 'Verified link collision and in-use upgrade rollback.'
Invoke-Checked $setup @('--quiet')
$second = Confirm-Installed $default $true
if ([version]$second -le [version]$first) { throw 'The upgrade did not change the product version.' }
Invoke-Checked $setup @('--quiet') -Temp $good
if ((Confirm-Installed $default $true) -ne $second) { throw 'Same-version repair registered a second product.' }
Write-Output 'Verified default installation, major upgrade and same-version repair with invalid TMP and/or TEMP.'
if (!$LifecycleOnly) {
    Invoke-Checked "$default\rowlens.exe" @('demo','--json')
    Invoke-Checked "$default\rowlens-desktop.exe" @('--smoke-test')
    Confirm-DesktopLaunch $default
    Write-Output 'Installed CLI, six-step guide and setup completion launch passed as a standard user.'
}
$remove = "$default\RowLens-Uninstall.exe"
Invoke-Checked $remove @('--quiet','--dir',$custom) -Code 87
Invoke-Checked $remove @() -CancelDialog -Code 1602
if ((Confirm-Installed $default $true) -ne $second) { throw 'Cancelling changed the installed product.' }
Write-Output 'Cancelled the uninstall confirmation and verified all original files.'
$lock = [IO.File]::OpenRead($remove)
try {
    Invoke-Checked $remove @('--quiet') -Code 1603
    if ((Confirm-Installed $default $true) -ne $second) { throw 'Blocked uninstall lost the registered product.' }
} finally { $lock.Dispose() }
Write-Output 'Verified invalid uninstall arguments and blocked self-removal rollback.'
Remove-TestProduct $default
foreach ($file in 'samples.csv','rules.rowlens.json','keep.txt') {
    if ([IO.File]::ReadAllText("$default\$file") -ne "preserve $file") { throw 'Uninstall modified an unrelated file.' }
}
Invoke-Checked $setup @('--quiet','--dir',$custom) -Tmp $good -Temp $good
$third = Confirm-Installed $custom $false
Invoke-Checked $setup @('--quiet') -Tmp "$env:SystemRoot\System32" -Temp "$env:SystemRoot\System32"
if ((Confirm-Installed $custom $false) -ne $third) { throw 'The selected location was not preserved.' }
Remove-TestProduct $custom
Write-Output 'Verified Chinese paths, shortcut choices, ZIP parity, uninstall and user data retention.'
