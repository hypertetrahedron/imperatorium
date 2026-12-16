<#
.SYNOPSIS
    Build Imperatorium from this checkout: this machine's binary and the two
    static Linux builds a remote Linux machine runs.

.DESCRIPTION
    `cargo build --release`, then the x86_64 and aarch64 musl builds that
    `imperatorium remote add` pushes to a Linux host (linked by the rust-lld
    that ships with Rust: no C cross toolchain needed). The binary in
    target\release finds them in target\<triple>\release, and
    `imperatorium install` copies them beside the installed binary, so a
    remote Linux machine can be added at any time.

    Arguments go on to the first `cargo build` (for example --workspace).
    rust\release\build.ps1 is the one that packages a release.

.EXAMPLE
    pwsh -File rust\build.ps1      # PowerShell 7: 5.1 can stop on cargo's stderr
    rust\target\release\imperatorium.exe install
#>
$ErrorActionPreference = 'Stop'
$hosts = 'x86_64-unknown-linux-musl', 'aarch64-unknown-linux-musl'
Push-Location $PSScriptRoot
try {
    cargo build --release @args
    if ($LASTEXITCODE) { throw 'cargo build failed' }
    if (Get-Command rustup -ErrorAction SilentlyContinue) {
        rustup target add @hosts
        if ($LASTEXITCODE) { throw 'rustup target add failed' }
    }
    foreach ($t in $hosts) {
        cargo build --release -p imperatorium --no-default-features --target $t
        if ($LASTEXITCODE) { throw "the $t build (for remote Linux machines) failed" }
    }
} finally {
    Pop-Location
}
