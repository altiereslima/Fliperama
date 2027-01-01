[CmdletBinding()]
param(
    [ValidateRange(1,64)]
    [int] $Jobs = 6,
    [string] $LibretroInclude = (Join-Path $PSScriptRoot '../xbox-libretro/deps/libretro-common/include'),
    [string] $VulkanTools
)

$ErrorActionPreference = 'Stop'
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
if (!(Test-Path -LiteralPath $vswhere)) { throw 'Instale as ferramentas C++ do Visual Studio.' }
$installation = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (!$installation) { throw 'O compilador C++ x64 do Visual Studio não foi encontrado.' }
& (Join-Path $installation 'Common7/Tools/Launch-VsDevShell.ps1') -Arch amd64 -HostArch amd64 -SkipAutomaticLocation

$cmake = Join-Path $installation 'Common7/IDE/CommonExtensions/Microsoft/CMake/CMake/bin/cmake.exe'
$ninja = Join-Path $installation 'Common7/IDE/CommonExtensions/Microsoft/CMake/Ninja/ninja.exe'
if (!(Test-Path -LiteralPath $cmake)) { throw 'Instale o componente Ferramentas do CMake para Windows no Visual Studio.' }
if (!(Test-Path -LiteralPath $ninja)) { $ninja = (Get-Command ninja.exe).Source }
if (!$VulkanTools -and $env:VULKAN_SDK) { $VulkanTools = Join-Path $env:VULKAN_SDK 'Bin' }
if ($VulkanTools) {
    $env:Path = "$(Resolve-Path -LiteralPath $VulkanTools);$env:Path"
    $env:VULKAN_SDK = $null
}
foreach ($tool in 'python.exe') {
    if (!(Get-Command $tool -ErrorAction SilentlyContinue)) {
        throw "Instale o Python 3 e inclua $tool no PATH."
    }
}
$xenia = Join-Path $PSScriptRoot 'edge'
$engineBuild = Join-Path $PSScriptRoot 'build/edge-msvc'
$dllBuild = Join-Path $PSScriptRoot 'build/edge-dll'
$engine = Join-Path $engineBuild 'bin/Windows/xenia_lr.exe'
$common = @('-G', 'Ninja', '-DCMAKE_BUILD_TYPE=Release', "-DCMAKE_MAKE_PROGRAM=$ninja", '-DCMAKE_C_COMPILER=cl')

& $cmake -S $xenia -B $engineBuild @common -DCMAKE_CXX_COMPILER=cl -DXENIA_ENABLE_LTO=OFF
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Push-Location $xenia
try {
    & python -c 'import runpy, sys; runpy.run_path("xenia-build.py")["generate_version_h"](sys.argv[1])' $engineBuild
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally { Pop-Location }
& $cmake --build $engineBuild --target xenia-lr --parallel $Jobs
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

& $cmake -S $PSScriptRoot -B $dllBuild @common "-DXENIA_LR_EXE=$engine" "-DLIBRETRO_INCLUDE_DIR=$LibretroInclude"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
& $cmake --build $dllBuild --parallel $Jobs
exit $LASTEXITCODE
