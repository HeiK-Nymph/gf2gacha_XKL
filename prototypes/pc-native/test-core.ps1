$ErrorActionPreference="Stop"
. .runtime/rust-poc/env.ps1
$env:PATH="$PWD\.runtime\native-bin;$PWD\.runtime\native-tools\ziglang;$(rustc --print sysroot)\lib\rustlib\x86_64-pc-windows-gnu\bin;$env:PATH"
$env:CARGO_TARGET_DIR="$PWD\.runtime\core-tests"
$env:RUSTFLAGS='-Clinker=rust-lld -Clinker-flavor=ld.lld'
cargo test --offline --manifest-path prototypes/pc-native/core-tests/Cargo.toml --lib
if($LASTEXITCODE){throw "core tests failed"}
