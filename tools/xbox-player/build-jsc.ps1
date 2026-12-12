# Standalone JIT-enabled library for the trusted Xbox player kit.
param(
    [Parameter(Mandatory)][string]$Python,
    [ValidateRange(1,32)][int]$Jobs=4
)
$ErrorActionPreference="Stop"
$root=Join-Path $PSScriptRoot "../../target/xbox-jsc"
$patch=Join-Path $PSScriptRoot "jsc-uwp.patch"
$revision="eed7c5b513ae9430fe2243659682318bb0df1928"
$Python=(Resolve-Path -LiteralPath $Python).Path
$null=New-Item -ItemType Directory -Force -Path $root
$root=(Resolve-Path -LiteralPath $root).Path
function Invoke-JscTool([string]$Tool, [string[]]$Arguments) {
    & $Tool @Arguments
    if($LASTEXITCODE){throw "$Tool exited with $LASTEXITCODE"}
}
function Get-JscArchive([string]$Url,[string]$Hash) {
    $file=Join-Path $root ($Url.Split("/")[-1])
    if(!(Test-Path -LiteralPath $file)){
        Invoke-JscTool curl.exe @("-fsSL","--retry","2",$Url,"-o",$file)
    }
    if((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $Hash){
        throw "Unexpected archive digest for $file"
    }
    return $file
}
function Expand-JscTool([string]$Url,[string]$Hash,[string]$Destination,[string]$Check,[string[]]$Files=@()){
    if(Test-Path -LiteralPath $Check){return}
    $archive=Get-JscArchive $Url $Hash
    Invoke-JscTool .\7z\7z.exe (@("x","-y",$archive,"-o$Destination")+ $Files)
    if(!(Test-Path -LiteralPath $Check)){throw "Missing $Check after extraction"}
}
Push-Location $root
try {
    if(!(Test-Path -LiteralPath "7z/7z.exe")){
        $mini=Get-JscArchive "https://github.com/ip7z/7zip/releases/download/26.06/7zr.exe" "E80DB2DAD715A6C5ADABE292D31ED54E11F4E9B99CA349827B50573B175891BC"
        $full=Get-JscArchive "https://github.com/ip7z/7zip/releases/download/26.06/7z2606-x64.exe" "9B697F65ECC2D9B0152F5EE96D72DDE522A7827690349D9307935DACF40F42EC"
        Invoke-JscTool $mini @("x","-y",$full,"-o7z")
    }
    Expand-JscTool "https://github.com/llvm/llvm-project/releases/download/llvmorg-22.1.8/LLVM-22.1.8-win64.exe" "16E5709785FEF73C854646241C4A92C5CD574318D1B33C63330DD7721903E55C" "llvm22" "llvm22/bin/clang-cl.exe" @("bin/clang*.exe","bin/lld*.exe","bin/llvm*.exe","bin/*.dll","lib/clang/*")
    Expand-JscTool "https://github.com/oneclick/rubyinstaller2/releases/download/RubyInstaller-4.0.10-1/rubyinstaller-4.0.10-1-x64.7z" "0D8F693BB4027378D2C92C285C0BB405F9825623BFBF2CAAD0D52ACABBD4978C" "ruby" "ruby/rubyinstaller-4.0.10-1-x64/bin/ruby.exe"
    Expand-JscTool "https://github.com/StrawberryPerl/Perl-Dist-Strawberry/releases/download/SP_54231_64bit/strawberry-perl-5.42.3.1-64bit-portable.zip" "6A081A811781C30ACA51DBC036AFD93092AF91E3297901F02C17043795A10690" "." "perl/bin/perl.exe" @("perl/bin/*","perl/lib/*","perl/vendor/*")
    Expand-JscTool "https://github.com/unicode-org/icu/releases/download/release-77-1/icu4c-77_1-Win64-MSVC2022.zip" "6B62471ED2895959D6A85C64C58572AC677734547FE8383E6E3FD706A06DC3FA" "icu" "icu/lib64/icuuc.lib"
    if(!(Test-Path "build-tools/cmake/data/bin/cmake.exe")){
        Invoke-JscTool $Python @("-m","pip","install","--only-binary=:all:","--target","build-tools","cmake==3.31.10","ninja==1.13.2","pyyaml==6.0.4")
    }
    if(!(Test-Path WebKit)){
        Invoke-JscTool git @("init","WebKit")
        Invoke-JscTool git @("-C","WebKit","config","core.longpaths","true")
        Invoke-JscTool git @("-C","WebKit","config","core.autocrlf","false")
        Invoke-JscTool git @("-C","WebKit","remote","add","origin","https://github.com/WebKit/WebKit.git")
        Invoke-JscTool git @("-C","WebKit","sparse-checkout","set","--skip-checks","Source/JavaScriptCore","Source/bmalloc","Source/WTF","Source/cmake","Source/ThirdParty/unifdef","Source/ThirdParty/ANGLE/changeset.h.in","Source/WebGPU","Source/WebCore/bindings/scripts","Tools/Scripts","Tools/TestWebKitAPI/Tests/JavaScriptCore")
        Invoke-JscTool git @("-C","WebKit","fetch","--depth=1","--filter=blob:none","origin",$revision)
        Invoke-JscTool git @("-C","WebKit","checkout","--detach","FETCH_HEAD")
    }
    if((git -C WebKit rev-parse HEAD) -ne $revision){throw "The WebKit checkout must match $revision"}
    if(!(git -C WebKit status --porcelain --untracked-files=no)){
        Invoke-JscTool git @("-C","WebKit","apply",$patch)
    } else {
        Invoke-JscTool git @("-C","WebKit","apply","--reverse","--check",$patch)
    }
    $vswhere=Join-Path ([Environment]::GetFolderPath("ProgramFilesX86")) "Microsoft Visual Studio/Installer/vswhere.exe"
    $vs=& $vswhere -latest -products "*" -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if(!$vs){throw "Install Visual Studio with the C++ x64 tools"}
    Import-Module "$vs\Common7\Tools\Microsoft.VisualStudio.DevShell.dll"
    Enter-VsDevShell -VsInstallPath $vs -Arch amd64 -HostArch amd64 -SkipAutomaticLocation -DevCmdArguments '-no_logo'
    $env:PYTHONPATH="$root\build-tools"
    $env:PATH="$root\llvm22\bin;$root\build-tools\cmake\data\bin;$root\build-tools\bin;$root\perl\bin;$root\ruby\rubyinstaller-4.0.10-1-x64\bin;$(Split-Path $Python);$root\icu\bin64;$env:PATH"
    $env:ICU_ROOT="$root\icu"
    $env:LC_ALL="C"
    $env:LANG="C"
    $env:CC="clang-cl"
    $env:CXX="clang-cl"
    Invoke-JscTool cmake.exe @("-S","WebKit","-B","out22","-G","Ninja","-DPORT=JSCOnly",
        "-DCMAKE_BUILD_TYPE=Release","-DENABLE_JIT=ON","-DENABLE_DFG_JIT=ON","-DENABLE_FTL_JIT=ON",
        "-DENABLE_WEBASSEMBLY=ON","-DENABLE_REMOTE_INSPECTOR=OFF","-DENABLE_API_TESTS=OFF",
        "-DENABLE_STATIC_JSC=OFF","-DENABLE_UNIFIED_BUILDS=ON","-DENABLE_WEBASSEMBLY_BBQJIT=ON",
        "-DENABLE_WEBASSEMBLY_OMGJIT=ON","-DUSE_SYSTEM_MALLOC=OFF","-DUSE_MIMALLOC=OFF",
        "-DPython_EXECUTABLE=$Python","-DICU_ROOT=$root\icu","-DCMAKE_LINKER=$root\llvm22\bin\lld-link.exe")
    Invoke-JscTool ninja.exe @("-C","out22","-j",$Jobs,"JavaScriptCore")
} finally {
    Pop-Location
}
