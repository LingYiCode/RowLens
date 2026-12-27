# Build from the exact files already selected for the Windows archive.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Payload,
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$Payload = (Resolve-Path -LiteralPath $Payload).Path
$Output = [IO.Path]::GetFullPath($Output)
if (Test-Path -LiteralPath $Output) { throw 'Select a new path for the setup executable.' }
$files = @('rowlens.exe','rowlens-desktop.exe','README.md','LICENSE','NOTICE','LICENSE-Lucide','THIRD-PARTY-NOTICES.txt')
$contents = @(Get-ChildItem -LiteralPath $Payload -Force)
if ((Compare-Object $files $contents.Name -CaseSensitive) -or
    ($contents | Where-Object { $_.PSIsContainer -or ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) })) {
    throw 'Expected exactly the two native binaries and five distribution documents.'
}
$inventory = ($files | ForEach-Object { "$_=" + (Get-FileHash -LiteralPath (Join-Path $Payload $_)).Hash }) -join ';'
$icon = (Resolve-Path -LiteralPath "$PSScriptRoot\..\..\assets\desktop\rowlens.ico").Path
$csc = "$env:SystemRoot\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
$wix = if ($env:WIX) { Join-Path $env:WIX 'bin' } else { Split-Path -Parent (Get-Command candle.exe -CommandType Application).Source }
# Stable per version, so an identical build repairs instead of registering
# a second product. Higher versions use the shared UpgradeCode in WiX.
$numbers = [int[]]$Version.Split('.')
if ($numbers[0] -gt 255 -or $numbers[1] -gt 255 -or $numbers[2] -gt 65535) { throw 'Version exceeds MSI limits.' }
$product = '{A0AADAE8-1E72-47C9-9200-' + ('{0:X4}{1:X4}{2:X4}' -f $numbers[0],$numbers[1],$numbers[2]) + '}'
$build = (New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid().ToString('N')))).FullName

function Assert-LimitedInstall([string]$Path) {
    $engine = New-Object -ComObject WindowsInstaller.Installer
    $db = $engine.OpenDatabase($Path, 0)
    try {
        $summary = $db.SummaryInformation(0)
        if (!([int]$summary.Property(15) -band 8)) { throw 'MSI is missing the limited-privileges flag.' }
        foreach ($query in @(
            'SELECT * FROM Property WHERE Property = ''ALLUSERS''',
            'SELECT * FROM Registry WHERE Root <> 1'
        )) {
            $view = $db.OpenView($query)
            $view.Execute()
            if ($view.Fetch()) { throw 'MSI must install only for the current user and register in HKCU.' }
            $view.Close()
            [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
        }
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($summary)
    } finally {
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($db)
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($engine)
    }
}

try {
    $msi = Join-Path $build 'RowLens.msi'
    $obj = Join-Path $build 'RowLens.wixobj'
    $definitions = @("-dProduct=$product", "-dVersion=$Version", "-dPayload=$Payload", "-dInventory=$inventory", "-dIcon=$icon")
    & "$wix\candle.exe" -nologo -arch x64 @definitions -out $obj "$PSScriptRoot\RowLens.wxs"
    if ($LASTEXITCODE) { throw 'Unable to compile the RowLens MSI.' }
    & "$wix\light.exe" -nologo -spdb -out $msi $obj
    if ($LASTEXITCODE) { throw 'Unable to link the RowLens MSI.' }
    Assert-LimitedInstall $msi
    $hash = (Get-FileHash -LiteralPath $msi).Hash
    $source = @"
[assembly: System.Reflection.AssemblyVersion("$Version.0")]
[assembly: System.Reflection.AssemblyFileVersion("$Version.0")]
[assembly: System.Reflection.AssemblyProduct("RowLens")]
[assembly: System.Reflection.AssemblyTitle("RowLens Setup")]
internal static class Package {
    internal const string Product = "$product", Version = "$Version", Hash = "$hash";
    internal const string Inventory = "$inventory";
}
"@
    [IO.File]::WriteAllText("$build\Package.cs", $source)
    $exe = Join-Path $build 'RowLensSetup.exe'
    $options = @('/nologo','/target:winexe','/platform:x64','/optimize+','/warnaserror+','/codepage:65001',
        "/out:$exe", "/win32icon:$icon", "/win32manifest:$PSScriptRoot\Setup.manifest", "/resource:$msi,RowLens.msi",
        '/reference:System.Windows.Forms.dll', '/reference:System.Drawing.dll')
    & $csc @options "$build\Package.cs" "$PSScriptRoot\Install.cs" "$PSScriptRoot\Wizard.cs"
    if ($LASTEXITCODE) { throw 'Unable to build the RowLens setup wizard.' }
    $image = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe))
    foreach ($entry in 'level="asInvoker" uiAccess="false"', '>system</dpiAwareness>', '>true</dpiAware>') {
        if (!$image.Contains($entry)) { throw "Setup manifest is missing $entry." }
    }
    [IO.Directory]::CreateDirectory((Split-Path -Parent $Output)) | Out-Null
    # A same-volume move would retain the build account's private temp ACL.
    # Create a new file inheriting the destination permissions, never overwrite.
    [IO.File]::Copy($exe, $Output, $false)
    Write-Output "Verified a limited, per-user RowLens $Version setup package."
} finally {
    Remove-Item -LiteralPath $build -Recurse -Force
}
