# Rebuild the end-to-end test fixtures from tests/fixtures/marker_fixture.rs.
# Requires a Rust toolchain (`rustc` on PATH or under %USERPROFILE%\.cargo\bin).
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$rustc = 'rustc'
if (-not (Get-Command $rustc -ErrorAction SilentlyContinue)) {
    $candidate = Join-Path $env:USERPROFILE '.cargo\bin\rustc.exe'
    if (Test-Path $candidate) { $rustc = $candidate } else { throw 'rustc not found' }
}
$src = Join-Path $here 'marker_fixture.rs'
$targetDir = Join-Path $here 'target'
$otherDir = Join-Path $here 'other'
New-Item -ItemType Directory -Force -Path $targetDir, $otherDir | Out-Null
$exe = Join-Path $targetDir 'MarkerTest.exe'
& $rustc -O -C target-feature=+crt-static $src -o $exe
if ($LASTEXITCODE -ne 0) { throw 'fixture build failed' }
Copy-Item -Force $exe (Join-Path $otherDir 'Other.exe')
Write-Output 'Fixtures rebuilt: target\MarkerTest.exe, other\Other.exe'
