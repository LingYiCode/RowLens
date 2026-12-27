# Build a per-user installer from the exact Windows archive payload.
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
$icon = (Resolve-Path -LiteralPath "$PSScriptRoot\..\..\assets\desktop\rowlens.ico").Path
$csc = "$env:SystemRoot\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
$build = (New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid().ToString('N')))).FullName

function Build-Program([string]$Exe, [string[]]$Sources) {
    $options = @('/nologo','/target:winexe','/platform:x64','/optimize+','/warnaserror+','/codepage:65001',
        "/out:$Exe", "/win32icon:$icon", "/win32manifest:$PSScriptRoot\Setup.manifest",
        '/reference:System.Windows.Forms.dll', '/reference:System.Drawing.dll', '/reference:System.IO.Compression.dll')
    & $csc @options "$build\Package.cs" "$PSScriptRoot\Deployment.cs" @Sources
    if ($LASTEXITCODE) { throw 'Unable to build the RowLens installer.' }
    $image = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($Exe))
    foreach ($entry in 'level="asInvoker" uiAccess="false"', '>system</dpiAwareness>', '>true</dpiAware>') {
        if (!$image.Contains($entry)) { throw "Setup manifest is missing $entry." }
    }
}

try {
    $root = (New-Item -ItemType Directory -Path "$build\files").FullName
    foreach ($file in $files) { [IO.File]::Copy("$Payload\$file", "$root\$file", $false) }
    $inventory = ($files | ForEach-Object { "$_=" + (Get-FileHash -LiteralPath "$root\$_").Hash }) -join ';'
    $source = @"
[assembly: System.Reflection.AssemblyVersion("$Version.0")]
[assembly: System.Reflection.AssemblyFileVersion("$Version.0")]
[assembly: System.Reflection.AssemblyProduct("RowLens")]
[assembly: System.Reflection.AssemblyTitle("RowLens Setup")]
internal static class Package {
    internal const string Version = "$Version";
    internal const string Inventory = "$inventory";
}
"@
    [IO.File]::WriteAllText("$build\Package.cs", $source)
    $uninstaller = "$root\RowLens-Uninstall.exe"
    Build-Program $uninstaller @("$PSScriptRoot\Uninstall.cs")
    $zip = "$build\RowLens.zip"
    [IO.Compression.ZipFile]::CreateFromDirectory($root, $zip)
    $full = $inventory + ';RowLens-Uninstall.exe=' + (Get-FileHash -LiteralPath $uninstaller).Hash
    [IO.File]::WriteAllText("$build\Package.cs", $source.Replace($inventory, $full))
    $exe = "$build\RowLensSetup.exe"
    Build-Program $exe @("/resource:$zip,RowLens.zip", "$PSScriptRoot\Install.cs", "$PSScriptRoot\Wizard.cs")
    [IO.Directory]::CreateDirectory((Split-Path -Parent $Output)) | Out-Null
    # Create a new output inheriting the destination's permissions.
    [IO.File]::Copy($exe, $Output, $false)
    Write-Output "Verified the per-user RowLens $Version setup and uninstall executables."
} finally {
    Remove-Item -LiteralPath $build -Recurse -Force
}
