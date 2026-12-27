param([switch]$Test,[string]$Sdk)
$ErrorActionPreference='Stop'
Push-Location $PSScriptRoot
$previousFlags=$env:CARGO_ENCODED_RUSTFLAGS
try {
    if ($Sdk) {
        $base=(Resolve-Path $Sdk).Path
        $env:LIB="$base\crt\lib\x86_64;$base\sdk\lib\um\x86_64;$base\sdk\lib\ucrt\x86_64"
        $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=Join-Path (rustc --print sysroot) 'lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe'
    }
    $target='x86_64-pc-windows-msvc'
    # Rust embeds dependency source paths in panic locations, even after stripping.
    # Keep crate names and line numbers without publishing the builder's home path.
    $cargoHome=if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
    $registry=Join-Path $cargoHome 'registry'
    $env:CARGO_ENCODED_RUSTFLAGS=@(
        '-C', 'target-feature=+crt-static',
        "--remap-path-prefix=$registry=cargo/registry"
    ) -join [char]31
    cargo build --locked --release --target $target
    if ($LASTEXITCODE) {throw 'Build failed'}
    if ($Test) {
        cargo test --locked --release --target $target
        if ($LASTEXITCODE) {throw 'Tests failed'}
    }
    New-Item -ItemType Directory -Force bin | Out-Null
    Copy-Item "target\$target\release\happy-zapret-setup.exe" bin -Force
    Get-FileHash bin\happy-zapret-setup.exe
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS=$previousFlags
    Pop-Location
}
