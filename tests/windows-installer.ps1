# A hosted VM is discarded after this job. Never create accounts on a dev PC
# or a self-hosted runner, and never accept a pull request as an input.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$Archive,
    [switch]$LifecycleOnly
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:ROWLENS_CI_HOST -ne 'github-hosted' -or $env:GITHUB_ACTIONS -ne 'true' -or
    !($env:GITHUB_EVENT_NAME -eq 'workflow_dispatch' -or
      ($env:GITHUB_EVENT_NAME -eq 'push' -and $env:GITHUB_REF -like 'refs/tags/v*'))) {
    throw 'Installer validation requires a disposable GitHub-hosted Windows release job.'
}
$stage = Join-Path $env:ProgramData ('RowLens-Test-' + [Guid]::NewGuid().ToString('N'))
$user = $null
New-Item -Path $stage -ItemType Directory | Out-Null
try {
    Copy-Item -LiteralPath $Installer -Destination "$stage\Setup.exe"
    Copy-Item -LiteralPath "$PSScriptRoot\windows\verify.ps1" -Destination $stage
    Expand-Archive -LiteralPath $Archive -DestinationPath "$stage\zip"
    $payload = @(Get-ChildItem -LiteralPath "$stage\zip" -Directory)
    if ($payload.Count -ne 1) { throw 'Expected exactly one ZIP directory.' }
    # Exercise an upgrade with the verified binaries, without
    # downloading or distributing any additional application version.
    & "$PSScriptRoot\..\installer\windows\build.ps1" -Payload $payload[0].FullName -Version '0.0.1' -Output "$stage\Earlier.exe"
    $name = 'rltest_' + [Guid]::NewGuid().ToString('N').Substring(0,10)
    $bytes = [Security.Cryptography.RandomNumberGenerator]::GetBytes(32)
    $password = ConvertTo-SecureString ('T7!' + [Convert]::ToBase64String($bytes)) -AsPlainText -Force
    $user = New-LocalUser -Name $name -Password $password
    $users = Get-LocalGroup -SID 'S-1-5-32-545'
    if (!(Get-LocalGroupMember -Group $users | Where-Object { $_.SID -eq $user.SID })) {
        Add-LocalGroupMember -Group $users -Member $user
    }
    $start = [Diagnostics.ProcessStartInfo]::new("$PSHOME\pwsh.exe")
    $start.UseShellExecute = $false
    $start.UserName = $name
    $start.Domain = '.'
    $start.Password = $password
    $start.LoadUserProfile = $true
    $start.WorkingDirectory = $stage
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    foreach ($arg in '-NoLogo','-NoProfile','-NonInteractive','-File',"$stage\verify.ps1",$user.SID.Value) {
        $start.ArgumentList.Add($arg)
    }
    if ($LifecycleOnly) { $start.ArgumentList.Add('-LifecycleOnly') }
    $child = [Diagnostics.Process]::Start($start)
    $stdout = $child.StandardOutput.ReadToEndAsync()
    $stderr = $child.StandardError.ReadToEndAsync()
    if (!$child.WaitForExit(300000)) {
        $child.Kill($true)
        throw 'Standard user verification timed out.'
    }
    Write-Output $stdout.Result
    if ($child.ExitCode) { throw "Standard user verification failed. $($stderr.Result)" }
    if ($LifecycleOnly) { return }
    # This separate renderer loads the real setup form. It never runs the
    # install button and it cannot capture anything outside that form.
    $csc = "$env:SystemRoot\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
    $icon = "$PSScriptRoot\..\assets\desktop\rowlens.ico"
    & $csc /nologo /target:exe /platform:x64 /codepage:65001 /warnaserror+ /reference:System.Windows.Forms.dll /reference:System.Drawing.dll "/win32icon:$icon" "/win32manifest:$PSScriptRoot\..\installer\windows\Setup.manifest" "/out:$stage\Preview.exe" "$PSScriptRoot\windows\Preview.cs"
    if ($LASTEXITCODE) { throw 'Cannot compile the wizard renderer.' }
    & "$stage\Preview.exe" "$stage\Setup.exe" "$PSScriptRoot\..\dist\installer-preview"
    if ($LASTEXITCODE) { throw 'Wizard rendering failed.' }
} finally {
    if ($user) { Remove-LocalUser -SID $user.SID }
    Remove-Item -LiteralPath $stage -Recurse -Force
}
