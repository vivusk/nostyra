# Checks that the crates the web edition compiles to WebAssembly build for
# wasm32-unknown-unknown without their native features (ipc-protocol `native`,
# config-layers `fs`). Target from rust-toolchain.toml; separate target dir so the
# desktop build cache is untouched. Exit code != 0 on the first failure.
$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    $common = @('--target', 'wasm32-unknown-unknown', '--target-dir', 'target/wasm-check')
    $checks = @(
        @('-p', 'content-file-source', '-p', 'system-catalog', '-p', 'rom-patch', '-p', 'disc-image', '-p', 'rom-identity', '-p', 'web-bindings', '-p', 'web-disk', '-p', 'web-cloud-sync', '-p', 'netplay-wire'),
        @('-p', 'nostyra-snes', '-p', 'nostyra-nes', '-p', 'nostyra-gb', '-p', 'nostyra-gba', '-p', 'nostyra-sega', '-p', 'nostyra-atari', '-p', 'nostyra-lynx', '-p', 'nostyra-psx', '-p', 'nostyra-nds', '-p', 'nostyra-n64', '-p', 'nostyra-dreamcast', '-p', 'nostyra-psp', '-p', 'nostyra-gamecube', '-p', 'nostyra-ps2'),
        @('-p', 'ipc-protocol', '--no-default-features'),
        @('-p', 'config-layers', '--no-default-features')
    )
    foreach ($crateArgs in $checks) {
        Write-Host "cargo clippy $($crateArgs -join ' ')"
        cargo clippy @crateArgs @common -- -D warnings
        if ($LASTEXITCODE -ne 0) { throw "wasm32 check failed: $($crateArgs -join ' ')" }
    }
    # std has no files and no clock there: it compiles, and then every call fails or panics. The
    # sync goes through crates/web-disk instead. Checked: what cargo compiled of cloud-sync, up
    # to the tests of each file.
    $sources = Get-Content target/wasm-check/wasm32-unknown-unknown/debug/deps/cloud_sync-*.d |
        ForEach-Object { $_ -split ' ' } | Where-Object { $_ -match 'cloud-sync[\\/]src[\\/].*\.rs$' } | Sort-Object -Unique
    if (-not $sources) { throw 'no sources of cloud-sync found' }
    $found = foreach ($file in $sources | Where-Object { (Split-Path -Leaf $_) -notin 'lib.rs', 'disk.rs' }) {
        $number = 0
        foreach ($line in Get-Content $file) {
            $number++
            if ($line -match '^#\[cfg\(test\)\]') { break }
            if ($line -match '^ *//') { continue }
            if ($line -cmatch 'std::fs|std::thread|SystemTime::now|std::time::.*Instant|\.(exists|symlink_metadata|read_dir|canonicalize|try_exists)\(\)' -or
                ($line -cmatch '\.(is_file|is_dir)\(\)' -and $line -cnotmatch '(meta|kind|file_type|\|t\| t)')) { "${file}:${number}: $line" }
        }
    }
    if ($found) { throw "use crate::disk, std has no files or clock in the browser:`n$($found -join "`n")" }
    Write-Host 'wasm32 crates OK'
}
finally { Pop-Location }
