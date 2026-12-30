# Build for Windows MSVC without embedding local source paths in Rust diagnostics.
param([switch]$Offline)

$ErrorActionPreference = 'Stop'
$previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
Push-Location -LiteralPath (Join-Path $PSScriptRoot 'Dock')
try {
    $sysroot = rustc --print sysroot
    if ($LASTEXITCODE) { throw 'Cannot determine rustc sysroot.' }
    $cargoHome = $env:CARGO_HOME
    if (!$cargoHome) { $cargoHome = Join-Path $HOME '.cargo' }
    $flags = @('-Ctarget-feature=+crt-static', '-Clink-arg=/PDBALTPATH:%_PDB%')
    # The last matching prefix wins. Keep the more specific mappings last.
    $paths = [ordered]@{
        home = $HOME
        temp = $env:TEMP
        source = $PSScriptRoot
        cargo = $cargoHome
        rust = $sysroot
        build = $env:CARGO_TARGET_DIR
    }
    foreach ($entry in $paths.GetEnumerator()) {
        if (!$entry.Value) { continue }
        $path = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($entry.Value)
        foreach ($prefix in @($path, $path.Replace('\', '/'))) {
            $flags += "--remap-path-prefix=$prefix=/lumadeck/$($entry.Key)"
        }
    }
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    $options = @('build', '--release', '--locked', '--workspace', '--bins')
    if ($Offline) { $options += '--offline' }
    cargo @options
    if ($LASTEXITCODE) { throw 'Cargo build failed.' }
}
finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
    Pop-Location
}
