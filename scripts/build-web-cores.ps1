# Builds Nostyra's own cores (scripts/own-cores.txt) as WebAssembly for the web edition's
# player into apps/launcher/src/player/cores/ (generated, git-ignored). SIMD is in every
# browser the web edition supports. Separate target dir: the flags would otherwise
# invalidate the other wasm builds. A core that draws with WebGPU also gets a .js
# (scripts/web-core-glue.mjs).
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
$out = Join-Path $repo 'apps/launcher/src/player/cores'
$target = Join-Path $repo 'target/web-cores'
$cores = Get-Content (Join-Path $PSScriptRoot 'own-cores.txt') |
    Where-Object { $_.Trim() -and -not $_.StartsWith('#') -and $_ -notmatch '\sdesktop\s*$' } |
    ForEach-Object { $package, $stem, $needs = $_.Trim() -split '\s+'; @{ Package = $package; Stem = $stem; Needs = $needs } }
$packages = $cores | ForEach-Object { '-p'; $_.Package }
$flags = $env:RUSTFLAGS
$env:RUSTFLAGS = '-C target-feature=+simd128 -C strip=symbols'
Push-Location $repo
try {
    & cargo build --locked --release --lib @packages --target wasm32-unknown-unknown --target-dir $target
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
} finally {
    Pop-Location
    $env:RUSTFLAGS = $flags
}
New-Item -ItemType Directory -Force $out | Out-Null
foreach ($core in $cores) {
    $file = Join-Path $out "$($core.Stem).wasm"
    $built = Join-Path $target "wasm32-unknown-unknown/release/$($core.Stem).wasm"
    if ($core.Needs -eq 'jit') {
        & node (Join-Path $PSScriptRoot 'web-core-glue.mjs') $built $out
        if ($LASTEXITCODE -ne 0) { throw "web-core-glue failed ($LASTEXITCODE)" }
    } else {
        Copy-Item $built $file -Force
    }
    Write-Host "$($core.Stem).wasm: $((Get-Item $file).Length) bytes"
}
