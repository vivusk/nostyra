# Builds the web edition's WebAssembly modules into apps/launcher/src/backend/web/
# (generated, git-ignored): wasm-pkg/ from crates/web-bindings with wasm-pack
# (0.15.0: cargo install wasm-pack --version 0.15.0 --locked), release build, wasm-opt
# by wasm-pack; wasm-cloud/ (cloud saves) from crates/web-cloud-sync with cargo alone, as
# it has no generated JavaScript. Prints the raw and gzip sizes of each .wasm.
$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
$outDir = Join-Path $repoRoot 'apps\launcher\src\backend\web\wasm-pkg'
if (-not (Get-Command wasm-pack -ErrorAction SilentlyContinue)) {
    throw 'wasm-pack not found: cargo install wasm-pack --version 0.15.0 --locked'
}
wasm-pack build (Join-Path $repoRoot 'crates\web-bindings') --target web --release --no-pack `
    --out-dir $outDir --out-name nostyra_web
if ($LASTEXITCODE -ne 0) { throw 'wasm-pack build failed' }

Push-Location $repoRoot
try {
    cargo build --release --target wasm32-unknown-unknown -p web-cloud-sync
    if ($LASTEXITCODE -ne 0) { throw 'cargo build of web-cloud-sync failed' }
} finally { Pop-Location }
$cloudDir = Join-Path $repoRoot 'apps\launcher\src\backend\web\wasm-cloud'
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repoRoot 'target' }
New-Item -ItemType Directory -Force $cloudDir | Out-Null
Copy-Item (Join-Path $targetDir 'wasm32-unknown-unknown\release\web_cloud_sync.wasm') `
    (Join-Path $cloudDir 'nostyra_cloud.wasm') -Force

foreach ($wasm in (Join-Path $outDir 'nostyra_web_bg.wasm'), (Join-Path $cloudDir 'nostyra_cloud.wasm')) {
    $bytes = [IO.File]::ReadAllBytes($wasm)
    $buffer = New-Object IO.MemoryStream
    $gzip = New-Object IO.Compression.GZipStream($buffer, [IO.Compression.CompressionLevel]::Optimal)
    $gzip.Write($bytes, 0, $bytes.Length)
    $gzip.Close()
    Write-Host ("{0}: {1:N0} bytes, {2:N0} gzip" -f (Split-Path -Leaf $wasm), $bytes.Length, $buffer.ToArray().Length)
}
