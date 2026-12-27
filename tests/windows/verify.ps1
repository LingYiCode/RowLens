# Invoked only by windows-installer.ps1 in a new, temporary local profile.
param([Parameter(Mandatory)][string]$ExpectedSid)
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
$key = 'HKCU:\Software\RowLens\Installation'
$default = "$local\Programs\RowLens"
$custom = "$local\行鉴 验收\自选 安装目录"
$menu = [Environment]::GetFolderPath('Programs') + '\行鉴 RowLens.lnk'
$desktop = [Environment]::GetFolderPath('DesktopDirectory') + '\行鉴 RowLens.lnk'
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

function Invoke-Checked([string]$Exe, [string[]]$Options, [string]$Tmp = $bad, [string]$Temp = $bad, [int]$Code = 0) {
    $info = [Diagnostics.ProcessStartInfo]::new($Exe)
    $info.UseShellExecute = $false
    $info.WorkingDirectory = $local
    $info.Environment['TMP'] = $Tmp
    $info.Environment['TEMP'] = $Temp
    $info.Environment['GPUI_ALLOW_SW_RENDERER'] = '1'
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    foreach ($option in $Options) { $info.ArgumentList.Add($option) }
    $child = [Diagnostics.Process]::Start($info)
    $stdout = $child.StandardOutput.ReadToEndAsync()
    $stderr = $child.StandardError.ReadToEndAsync()
    if (!$child.WaitForExit(100000)) {
        $child.Kill($true)
        throw "Timeout in $([IO.Path]::GetFileName($Exe))."
    }
    if ($child.ExitCode -ne $Code) {
        throw "$([IO.Path]::GetFileName($Exe)) exited with $($child.ExitCode), expected $Code."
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

function Confirm-Installed([string]$Target, [bool]$HasDesktop) {
    $installed = Get-ItemProperty -LiteralPath $key
    if ($installed.Product -notmatch '^\{A0AADAE8-1E72-47C9-9200-[A-F0-9]{12}\}$' -or
        $installed.Location.TrimEnd('\') -ne $Target -or (Test-Path $desktop) -ne $HasDesktop) {
        throw 'Invalid per-user registration or desktop selection.'
    }
    $shell = New-Object -ComObject WScript.Shell
    foreach ($link in $menu,$desktop) {
        if ($link -eq $desktop -and !$HasDesktop) { continue }
        if (!(Test-Path -LiteralPath $link) -or $shell.CreateShortcut($link).TargetPath -ne "$Target\rowlens-desktop.exe") {
            throw 'The installed shortcut does not launch the approved desktop binary.'
        }
    }
    foreach ($file in $reference) {
        if ((Get-FileHash -LiteralPath "$Target\$($file.Name)").Hash -ne (Get-FileHash -LiteralPath $file.FullName).Hash) {
            throw "ZIP and installed bytes differ for $($file.Name)."
        }
    }
    return $installed.Product
}

function Remove-TestProduct([string]$Product, [string]$Target) {
    Invoke-Checked "$env:SystemRoot\System32\msiexec.exe" @('/x',$Product,'/qn','/norestart')
    if ((Test-Path $menu) -or (Test-Path $desktop) -or (Get-ItemPropertyValue $key Product -ErrorAction SilentlyContinue)) {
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
    $app = $open.Invoke($null, [object[]]@($Target))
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
foreach ($file in 'samples.csv','rules.rowlens.json','keep.txt') {
    [IO.File]::WriteAllText("$default\$file", "preserve $file")
}
$original = [IO.File]::ReadAllBytes($desktop)
$replacement = (New-Object -ComObject WScript.Shell).CreateShortcut($desktop)
$replacement.TargetPath = "$default\keep.txt"
$replacement.Save()
$replacementHash = (Get-FileHash -LiteralPath $desktop).Hash
Invoke-Checked $setup @('--quiet') -Code 1603
if ((Get-FileHash -LiteralPath $desktop).Hash -ne $replacementHash -or
    (Get-ItemPropertyValue $key Product) -ne $first) { throw 'Upgrade overwrote an unrelated shortcut.' }
[IO.File]::WriteAllBytes($desktop, $original)
Invoke-Checked $setup @('--quiet')
$second = Confirm-Installed $default $true
if ($first -eq $second) { throw 'The upgrade did not change the MSI product.' }
Invoke-Checked $setup @('--quiet') -Temp $good
if ((Confirm-Installed $default $true) -ne $second) { throw 'Same-version repair registered a second product.' }
Write-Output 'Verified default installation, major upgrade and same-version repair with invalid TMP and/or TEMP.'
Invoke-Checked "$default\rowlens.exe" @('demo','--json')
Invoke-Checked "$default\rowlens-desktop.exe" @('--smoke-test')
Confirm-DesktopLaunch $default
Write-Output 'Installed CLI, six-step guide and setup completion launch passed as a standard user.'
Remove-TestProduct $second $default
foreach ($file in 'samples.csv','rules.rowlens.json','keep.txt') {
    if ([IO.File]::ReadAllText("$default\$file") -ne "preserve $file") { throw 'Uninstall modified an unrelated file.' }
}
Invoke-Checked $setup @('--quiet','--dir',$custom) -Tmp $good -Temp $good
$third = Confirm-Installed $custom $false
Invoke-Checked $setup @('--quiet') -Tmp "$env:SystemRoot\System32" -Temp "$env:SystemRoot\System32"
if ((Confirm-Installed $custom $false) -ne $third) { throw 'The selected location was not preserved.' }
Remove-TestProduct $third $custom
Write-Output 'Verified Chinese paths, shortcut choices, ZIP parity, uninstall and user data retention.'
