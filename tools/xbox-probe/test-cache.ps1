# Windows PC smoke test. Requires Developer Mode and the x64 VC runtime package.
# Only register this disposable layout if the probe identity is currently unused.
param([Parameter(Mandatory)][string]$Package)
$ErrorActionPreference = 'Stop'
$packageFile = (Resolve-Path -LiteralPath $Package).Path
$identity = 'WhateverEngine.XboxProbe'
if (Get-AppxPackage -Name $identity) { throw 'The probe is already registered for this Windows user. Use a disposable user or unregister your test install first.' }
$dir = Join-Path $PSScriptRoot "../../target/xbox-probe/test-$([guid]::NewGuid())"
$layout = (New-Item -ItemType Directory -Path $dir).FullName
$sdk = "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.0.26100.0\x64"
& "$sdk\makeappx.exe" unpack /p $packageFile /d $layout /o | Out-Null
if ($LASTEXITCODE) { throw 'Cannot unpack test package' }

function Stop-TestInstance {
    Get-Process XboxProbe -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq "$layout\XboxProbe.exe" } | Stop-Process -Force
}
function Test-Launch([string]$pattern) {
    Stop-TestInstance
    $start = [DateTime]::UtcNow
    Start-Process explorer.exe -ArgumentList "shell:AppsFolder\$($pkg.PackageFamilyName)!Probe" -WindowStyle Hidden
    $deadline = $start.AddMinutes(3)
    do {
        Start-Sleep -Milliseconds 250
        $file = Get-Item -LiteralPath "$state\mod.txt" -ErrorAction SilentlyContinue
        if ($file -and $file.LastWriteTimeUtc -ge $start) {
            $msg = [IO.File]::ReadAllText($file.FullName)
            if ($msg -match $pattern) {
                if ([IO.File]::ReadAllText("$state\native.txt") -notmatch 'clear presented' -or
                    [IO.File]::ReadAllText("$state\probe.txt") -notmatch 'triangle presented') { throw 'Graphics presentation checks failed' }
                Write-Output $msg
                return
            }
            if ($msg -match '^VM .*failed|^Pulley /') { throw "Unexpected mod result: $msg" }
        }
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "Timed out waiting for $pattern"
}
try {
    Add-AppxPackage -Register "$layout\AppxManifest.xml"
    $pkg = Get-AppxPackage -Name $identity
    if ($pkg.InstallLocation -ne $layout) { throw 'Unexpected probe registration' }
    $state = Join-Path $env:LOCALAPPDATA "Packages\$($pkg.PackageFamilyName)\LocalState"
    Test-Launch 'returned 42\. .*bundled cache'
    Stop-TestInstance
    $source = Join-Path $layout 'mods\xbox_probe\scripts\index.ts'
    $original = [IO.File]::ReadAllText($source)
    $modified = $original.Replace('6 * 7', '6 * 8')
    if ($original -eq $modified) { throw 'Probe fixture changed. Update the invalidation test.' }
    [IO.File]::WriteAllText($source, $modified)
    Test-Launch 'returned 48\. .*compiled and cached'
    Test-Launch 'returned 48\. .*local cache'
} finally {
    $ours = Get-AppxPackage -Name $identity
    if ($ours -and $ours.InstallLocation -eq $layout) {
        Stop-TestInstance
        Remove-AppxPackage $ours.PackageFullName
    }
}
