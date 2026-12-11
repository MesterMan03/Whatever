# Optional development runtime. Stage only the standalone JS engine and dependencies.
param([ValidateSet("release","debug")][string]$Profile = "release")
$ErrorActionPreference = "Stop"
if ([Environment]::OSVersion.Platform -ne "Win32NT" -or ![Environment]::Is64BitProcess) {
    throw "JavaScriptCore setup needs 64-bit Windows"
}
$target = Join-Path $PSScriptRoot "../target"
$cache = Join-Path $target "jsc"
$destination = Join-Path $target "$Profile/jsc"
New-Item -ItemType Directory -Force $cache, $destination | Out-Null
$path = Join-Path $cache "webkit-2410.zip"
if (!(Test-Path -LiteralPath $path)) {
    Invoke-WebRequest -Uri "https://cdn.playwright.dev/dbazure/download/playwright/builds/webkit/2410/webkit-win64.zip" -OutFile $path
}
if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne "EDAB705C312C5D340F3DC11DE54520D5633F37839648AD6D781E899FD9B7D9EB") {
    throw "Unexpected WebKit archive digest. Check $path before retrying."
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [IO.Compression.ZipFile]::OpenRead($path)
try {
    foreach ($dll in "JavaScriptCore.dll","icudt77.dll","icuin77.dll","icuuc77.dll","msvcp140.dll","msvcp140_2.dll","vcruntime140.dll","vcruntime140_1.dll") {
        $entry = $archive.GetEntry($dll)
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $destination $dll), $true)
    }
} finally {
    $archive.Dispose()
}
Write-Output "Staged optional JavaScriptCore runtime in $destination"
