param([switch]$Test,[string]$Sdk)
$ErrorActionPreference='Stop'
Push-Location $PSScriptRoot
try {
    if ($Sdk) {
        $base=(Resolve-Path $Sdk).Path
        $env:LIB="$base\crt\lib\x86_64;$base\sdk\lib\um\x86_64;$base\sdk\lib\ucrt\x86_64"
        $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=Join-Path (rustc --print sysroot) 'lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe'
    }
    $target='x86_64-pc-windows-msvc'
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS='-C target-feature=+crt-static'
    cargo build --locked --release --target $target
    if ($LASTEXITCODE) {throw 'Build failed'}
    if ($Test) {
        cargo test --locked --release --target $target
        if ($LASTEXITCODE) {throw 'Tests failed'}
    }
    New-Item -ItemType Directory -Force bin | Out-Null
    Copy-Item "target\$target\release\happy-zapret-setup.exe" bin -Force
    Get-FileHash bin\happy-zapret-setup.exe
} finally {Pop-Location}
