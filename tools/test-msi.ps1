param(
    [Parameter(Mandatory=$true)][string]$Package,
    [Parameter(Mandatory=$true)][string]$PreviousPackage,
    [Parameter(Mandatory=$true)][string]$Version,
    [Parameter(Mandatory=$true)][string]$PreviousVersion,
    [string]$RebuiltPackage
)
$ErrorActionPreference = 'Stop'
if (!$env:RUNNER_TEMP) { throw 'Run this test in a disposable Windows environment' }
$destination = Join-Path $env:RUNNER_TEMP 'Whatever MSI Test'
$bin = Join-Path $destination 'bin'
$cli = Join-Path $bin 'wmod.exe'
$project = Join-Path $env:RUNNER_TEMP 'MSI upgrade project'
$shortcut = Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'Whatever Engine\Whatever Editor.lnk'
$classes = 'HKLM:\Software\Classes'
$projectType = 'WhateverEngine.Project'
$archiveType = 'WhateverEngine.Archive'
$archiveClass = '{1E058DF4-D9FF-44CD-8CB2-640C06761A63}'
$uninstallKeys = @('HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
                   'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*')
function Get-EditorEntries {
    Get-ItemProperty $uninstallKeys -ErrorAction SilentlyContinue | Where-Object DisplayName -eq 'Whatever Editor'
}
function Get-MachinePath {
    [Environment]::GetEnvironmentVariable('Path','Machine') -split ';' |
        Where-Object { $_ } | ForEach-Object { $_.TrimEnd('\') }
}
function Invoke-Msi($Action, $File, [string[]]$Extra = @(), [int[]]$Expected = @(0,3010)) {
    $filePath = (Resolve-Path -LiteralPath $File).Path
    $log = Join-Path $env:RUNNER_TEMP ("msi-{0}.log" -f [Guid]::NewGuid())
    $arguments = @($Action, ('"' + $filePath + '"'), '/qn', '/norestart', '/l*v', ('"' + $log + '"')) + $Extra
    $proc = Start-Process msiexec.exe -ArgumentList $arguments -WindowStyle Hidden -Wait -PassThru
    if ($proc.ExitCode -notin $Expected) {
        Get-Content $log | Select-String 'Return value 3' -Context 6,1 | Out-Host
        throw "Unexpected Windows Installer exit $($proc.ExitCode). See $log"
    }
}
function Assert-Installation([string]$ExpectedVersion) {
    $entries = @(Get-EditorEntries)
    if ($entries.Count -ne 1 -or $entries[0].DisplayVersion -ne $ExpectedVersion) {
        throw "Expected one installed editor at version $ExpectedVersion. Found $($entries.DisplayVersion -join ', ')"
    }
    # A system-wide VC runtime could otherwise hide a missing private DLL on a CI runner.
    $libraries = Get-Content -Raw -LiteralPath (Join-Path $bin 'native-libraries.json') | ConvertFrom-Json
    $expectedDlls = @(
        $libraries.player
        foreach ($program in $libraries.programs.PSObject.Properties) { $program.Value }
        # Older editor packages have no optional runtime extensions.
        if ($libraries.extensions) { $libraries.extensions }
    ) | Sort-Object -Unique
    $installedDlls = Get-ChildItem -LiteralPath $bin -Filter '*.dll' -File | Select-Object -ExpandProperty Name
    $difference = Compare-Object @($expectedDlls) @($installedDlls)
    if ($difference) { throw "Installed DLLs differ from the package manifest: $($difference.InputObject -join ', ')" }
    $actual = & $cli --version
    if ($LASTEXITCODE -ne 0 -or $actual -ne "wmod $ExpectedVersion") {
        throw "Expected wmod $ExpectedVersion at $bin, got '$actual' with exit code $LASTEXITCODE"
    }
    $registered = @(Get-MachinePath)
    if (@($registered | Where-Object { $_ -eq $bin }).Count -ne 1) { throw 'Expected one editor PATH entry' }
    foreach ($entry in $before) { if ($entry -notin $registered) { throw "Missing PATH entry $entry" } }
    if (!(Test-Path -LiteralPath $shortcut)) { throw 'Missing Start menu shortcut' }
    $target = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut).TargetPath
    if ($target -ne (Join-Path $bin 'whatever-editor.exe')) { throw "Unexpected shortcut target $target" }
    if ($ExpectedVersion -eq $Version) {
        $server = (Get-Item "$classes\CLSID\$archiveClass\InprocServer32").GetValue('')
        if ($server -ne (Join-Path $bin 'whatever-explorer.dll') -or
            (Get-Item "$classes\$archiveType\CLSID").GetValue('') -ne $archiveClass) {
            throw 'Invalid Explorer namespace registration'
        }
        foreach ($ext in '.wmod', '.wpak') {
            if ((Get-Item "$classes\$ext").GetValue('') -ne $archiveType -or
                (Get-Item "$classes\SystemFileAssociations\$ext\CLSID").GetValue('') -ne $archiveClass) {
                throw "Missing $ext association"
            }
        }
        $extension = Get-Item -LiteralPath "$classes\.wproject"
        $open = (Get-Item -LiteralPath "$classes\$projectType\shell\open\command").GetValue('')
        $icon = (Get-Item -LiteralPath "$classes\$projectType\DefaultIcon").GetValue('')
        if ($extension.GetValue('') -ne $projectType -or $open -ne ('"' + $target + '" "%1"')) {
            throw "Unexpected .wproject open command: $open"
        }
        $resolved = New-Object Text.StringBuilder 32768
        $capacity = [uint32]$resolved.Capacity
        if ([EditorShell]::AssocQueryString(0, 2, '.wproject', 'open', $resolved, [ref]$capacity) -ne 0 -or
            $resolved.ToString() -ne $target) {
            throw "Explorer resolved .wproject to '$resolved'"
        }
        if ($icon -ne ('"' + $target + '",0') -or
            $projectType -notin (Get-Item -LiteralPath "$classes\.wproject\OpenWithProgids").GetValueNames()) {
            throw 'Missing project icon or Open With registration'
        }
        if ([EditorShell]::ExtractIconEx($target, -1, [IntPtr]::Zero, [IntPtr]::Zero, 0) -lt 1) {
            throw 'Installed editor executable has no embedded icon'
        }
    }
}
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class EditorShell {
    [DllImport("shlwapi.dll", CharSet = CharSet.Unicode)]
    public static extern int AssocQueryString(uint flags, uint kind, string extension, string verb, System.Text.StringBuilder result, ref uint capacity);
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    public static extern uint ExtractIconEx(string file, int index, IntPtr large, IntPtr small, uint count);
}
'@
if (@(Get-EditorEntries).Count -or (Test-Path $destination) -or (Test-Path $project)) {
    throw 'This test requires a clean machine and unused fixture paths'
}
$before = @(Get-MachinePath)
$active = $null
try {
    Invoke-Msi '/i' $PreviousPackage @(('INSTALLFOLDER="' + $destination + '"'))
    $active = $PreviousPackage
    Assert-Installation $PreviousVersion
    & $cli project create $project --id upgrade_fixture --name 'Upgrade Fixture'
    if ($LASTEXITCODE -ne 0) { throw 'Previous CLI could not create the project' }

    # A user launching the new MSI does not supply their previous custom folder.
    Invoke-Msi '/i' $Package
    $active = $Package
    Assert-Installation $Version
    $manifest = Join-Path $project 'whatever.wproject'
    & (Join-Path $bin 'whatever-editor.exe') $manifest --check | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'Upgraded editor could not open the previous project' }

    Remove-Item -LiteralPath $cli
    Invoke-Msi '/fomus' $Package
    Assert-Installation $Version
    Invoke-Msi '/i' $PreviousPackage @() @(1603)
    Assert-Installation $Version
    if ($RebuiltPackage) {
        Invoke-Msi '/i' $RebuiltPackage
        $active = $RebuiltPackage
        Assert-Installation $Version
    }
    # Release the in-process extension before MSI tries to remove it.
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'test-explorer.ps1') -Cli $cli -Project $project
    if ($LASTEXITCODE) { throw 'Installed Explorer namespace test failed' }
} finally {
    if ($active) { Invoke-Msi '/x' $active }
}
if (@(Get-EditorEntries).Count -or (Test-Path $cli) -or (Test-Path $shortcut) -or ($bin -in @(Get-MachinePath))) {
    throw 'Uninstall left editor registration, files, shortcut or PATH entry behind'
}
if (!(Test-Path $manifest)) { throw 'Uninstall removed the project' }
if ((Test-Path "$classes\$archiveType") -or (Test-Path "$classes\CLSID\$archiveClass") -or
    (Test-Path (Join-Path $bin 'whatever-explorer.dll'))) {
    throw 'Uninstall left the Explorer extension behind'
}
foreach ($ext in '.wmod', '.wpak') {
    if ((Test-Path "$classes\SystemFileAssociations\$ext\CLSID") -or
        ((Test-Path "$classes\$ext") -and (Get-Item "$classes\$ext").GetValue('') -eq $archiveType)) {
        throw "Uninstall left the $ext association behind"
    }
}
if ((Test-Path "$classes\$projectType") -or
    ((Get-Item "$classes\.wproject" -ErrorAction SilentlyContinue) -and
     (Get-Item "$classes\.wproject").GetValue('') -eq $projectType)) {
    throw 'Uninstall left the editor project association behind'
}
Write-Output "Verified $PreviousVersion to $Version, custom folder, single registration, project, repair, downgrade rejection and uninstall."
