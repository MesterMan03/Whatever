# Stage the standalone JS engine and its private dependencies.
param(
    [ValidateSet("release","debug")][string]$Profile = "release",
    [string]$Destination
)
$ErrorActionPreference = "Stop"
# Rendering download progress in Windows PowerShell slows down unattended exports.
$ProgressPreference = "SilentlyContinue"
# An editor started under PowerShell 7 can pass its module path to Windows
# PowerShell 5.1. Resolve the matching hashing and download cmdlets locally.
Import-Module (Join-Path $PSHOME "Modules/Microsoft.PowerShell.Utility")
if ([Environment]::OSVersion.Platform -ne "Win32NT" -or ![Environment]::Is64BitProcess) {
    throw "JavaScriptCore setup needs 64-bit Windows"
}
$target = Join-Path $PSScriptRoot "../target"
$cache = Join-Path $target "jsc"
if (!$Destination) { $Destination = Join-Path $target "$Profile/jsc" }
New-Item -ItemType Directory -Force $cache, $destination | Out-Null
$path = Join-Path $cache "webkit-2410.zip"
if (!(Test-Path -LiteralPath $path)) {
    Invoke-WebRequest -UseBasicParsing -Uri "https://cdn.playwright.dev/dbazure/download/playwright/builds/webkit/2410/webkit-win64.zip" -OutFile $path
}
if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne "EDAB705C312C5D340F3DC11DE54520D5633F37839648AD6D781E899FD9B7D9EB") {
    throw "Unexpected WebKit archive digest. Check $path before retrying."
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [IO.Compression.ZipFile]::OpenRead($path)
try {
    foreach ($dll in "JavaScriptCore.dll","icudt77.dll","icuin77.dll","icuuc77.dll","msvcp140.dll","msvcp140_2.dll","vcruntime140.dll","vcruntime140_1.dll") {
        $entry = $archive.GetEntry($dll)
        $file = Join-Path $destination $dll
        # A running game may already have the correct DLL mapped. Leave it in place.
        if (Test-Path -LiteralPath $file) {
            $stream = $entry.Open()
            try {
                if ((Get-FileHash -InputStream $stream).Hash -eq (Get-FileHash -LiteralPath $file).Hash) {
                    continue
                }
            } finally {
                $stream.Dispose()
            }
        }
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $file, $true)
    }
} finally {
    $archive.Dispose()
}
Copy-Item -LiteralPath (Join-Path $PSScriptRoot "../engine/resources/JSC-LICENSES.txt") -Destination $destination -Force
Write-Output "Staged optional JavaScriptCore runtime in $destination"
