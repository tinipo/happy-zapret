param([switch]$Test)
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    $framework = "$env:windir\Microsoft.NET\Framework64\v4.0.30319"
    $compiler = Join-Path $framework 'csc.exe'
    $options = @('/nologo','/codepage:65001','/optimize+','/platform:x64',"/lib:$framework\WPF",
        '/r:System.Web.Extensions.dll','/r:System.IO.Compression.FileSystem.dll','/r:System.IO.Compression.dll',
        '/r:Microsoft.VisualBasic.dll','/r:System.Xaml.dll','/r:WindowsBase.dll','/r:PresentationCore.dll',
        '/r:PresentationFramework.dll','/win32icon:stars.ico','/resource:animation.gif,animation')
    New-Item -ItemType Directory -Force bin | Out-Null
    $lld=Join-Path (rustc --print sysroot) 'lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe'
    & rustc tray.rs --edition 2021 --target x86_64-pc-windows-msvc -C "linker=$lld" -C panic=abort -C opt-level=s -C lto -C link-arg=/entry:entry -C link-arg=/nodefaultlib -o bin\happy-tray.exe
    if ($LASTEXITCODE) {throw 'Tray build failed'}
    $options += '/resource:bin\happy-tray.exe,tray'
    & $compiler @options /target:winexe /out:bin\happy-zapret-setup.exe *.cs
    if ($LASTEXITCODE) {throw 'Build failed'}
    if ($Test) {
        & $compiler @options /main:Tests /out:bin\tests.exe *.cs tests\Tests.cs
        if ($LASTEXITCODE) {throw 'Test build failed'}
        & .\bin\tests.exe
        if ($LASTEXITCODE) {throw 'Tests failed'}
    }
    Get-FileHash .\bin\happy-zapret-setup.exe
} finally {
    Pop-Location
}
