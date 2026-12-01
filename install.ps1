<#
.SYNOPSIS
    Install Imperatorium on Windows in one line:

        irm https://github.com/hypertetrahedron/imperatorium/releases/latest/download/install.ps1 | iex

.DESCRIPTION
    Downloads the imperatorium binary for this machine from the release, and
    the two Linux builds (x86_64, aarch64) a remote Linux machine runs, checks
    each one's SHA-256 against the release's manifest, puts them in
    %LOCALAPPDATA%\Programs\imperatorium (the Linux ones in targets\<triple>),
    and runs `imperatorium install`, which asks its few questions and sets
    everything up. Nothing else is downloaded; no administrator rights are
    needed.

    Piped into iex it takes no parameters; these environment variables stand
    in for them:
        IMPERATORIUM_VERSION   a specific release, 0.4.0 or v0.4.0 (default: the newest)
        IMPERATORIUM_CHANNEL   stable (default) or preview
        IMPERATORIUM_RELEASES  another release folder (a mirror, or a test server)
    IMPERATORIUM_RELEASES wins over IMPERATORIUM_VERSION, which wins over
    IMPERATORIUM_CHANNEL.

    To read it first, save it (irm <the same URL> -OutFile install.ps1),
    read it, then run .\install.ps1.

    The whole script is one function, called on the last line: a download
    that is cut short runs nothing.

    Saved and run as a file, parameters work, and anything after them is
    passed to `imperatorium install` (for example --dry-run). -Version and
    -Channel and -From take the same values as the variables above.
#>
param(
    [string]$Channel = $(if ($env:IMPERATORIUM_CHANNEL) { $env:IMPERATORIUM_CHANNEL } else { 'stable' }),
    [string]$Version = $env:IMPERATORIUM_VERSION,
    [string]$From = $env:IMPERATORIUM_RELEASES,
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$InstallArgs = @()
)

function Install-Imperatorium {
    param([string]$Channel, [string]$Version, [string]$From, [string[]]$InstallArgs)
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'   # Invoke-WebRequest is many times slower with it
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $repo = 'https://github.com/hypertetrahedron/imperatorium/releases'
    $base = if ($From) { $From.TrimEnd('/') }
            elseif ($Version) { "$repo/download/v$($Version.TrimStart('v'))" }
            elseif ($Channel -eq 'preview') { "$repo/download/preview" }
            else { "$repo/latest/download" }

    # The binary is run after a checksum that comes from the same place, so a
    # base that can be altered in transit would hand over the machine: https,
    # or http on this machine (the local release server of CI's smoke tests).
    if ($From -and $base -notmatch '^(https://|http://(127\.0\.0\.1|localhost|\[::1\])([:/]|$))') {
        throw "IMPERATORIUM_RELEASES / -From must be an https:// address (or http:// on this machine), not '$From'. Nothing was downloaded."
    }

    $arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64' -or $env:PROCESSOR_ARCHITEW6432 -eq 'ARM64') { 'aarch64' } else { 'x86_64' }
    $triple = "$arch-pc-windows-msvc"

    Write-Host "Imperatorium: reading $base/manifest.json"
    $manifest = Invoke-RestMethod -Uri "$base/manifest.json" -UseBasicParsing
    $asset = $manifest.assets.$triple
    if (-not $asset) { throw "this release ($($manifest.version)) has no build for $triple" }

    $dir = Join-Path $env:LOCALAPPDATA 'Programs\imperatorium'
    New-Item -ItemType Directory -Force $dir | Out-Null
    $exe = Join-Path $dir 'imperatorium.exe'
    $tmp = Join-Path $dir 'imperatorium.download'

    # Every file is fetched and checked before any is put in place: one that
    # fails its SHA-256 leaves nothing installed.
    $fetched = @()
    $fetch = {
        param($a, $to)
        Invoke-WebRequest -Uri "$base/$($a.file)" -OutFile $to -UseBasicParsing
        $got = (Get-FileHash $to -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($got -ne $a.sha256.ToLowerInvariant()) {
            $fetched + $to | ForEach-Object { Remove-Item $_ -Force -ErrorAction SilentlyContinue }
            throw "SHA-256 mismatch for $($a.file): got $got, the manifest says $($a.sha256). Nothing was installed."
        }
        Write-Host "   SHA-256 checked: $got"
    }
    Write-Host "Imperatorium $($manifest.version): downloading $($asset.file)"
    & $fetch $asset $tmp
    $fetched += $tmp

    # The Linux builds a remote machine runs, in targets\<triple> beside the
    # exe, where the dispatcher looks for them: a remote Linux host can be
    # added at any time without fetching anything then.
    $hosts = @()
    foreach ($t in 'x86_64-unknown-linux-musl', 'aarch64-unknown-linux-musl') {
        $a = $manifest.assets.$t
        if (-not $a) { Write-Warning "this release has no $t build; ``imperatorium update`` fetches it later"; continue }
        $hdir = Join-Path $dir "targets\$t"
        New-Item -ItemType Directory -Force $hdir | Out-Null
        $htmp = Join-Path $hdir 'imperatorium.download'
        Write-Host "Imperatorium: downloading $($a.file) (for remote Linux machines)"
        & $fetch $a $htmp
        $fetched += $htmp
        $hosts += $htmp
    }

    # A running copy (a hook, the dispatcher) cannot be overwritten, but it can
    # be renamed out of the way.
    # (Named as `imperatorium update` names them, so its next run prunes it.)
    if (Test-Path $exe) {
        Rename-Item $exe ("imperatorium.old-" + (Get-Date -Format 'yyyyMMdd-HHmmss-fff')) -Force
    }
    Move-Item $tmp $exe
    foreach ($h in $hosts) { Move-Item $h ($h -replace '\.download$', '') -Force }
    return $exe
}

# Only the download is in the function; `imperatorium install` runs here, on
# the console itself, so its questions (which end without a newline) show as
# they are asked.
$exe = Install-Imperatorium -Channel $Channel -Version $Version -From $From -InstallArgs $InstallArgs
& $exe install @InstallArgs
$code = $LASTEXITCODE
# Run as a file, the exit code is the script's. Piped into iex, `exit` would
# close the person's PowerShell window (or end the script that ran iex), so
# it is only reported. Under iex $PSCommandPath is the caller's, if any.
$asFile = $PSCommandPath -and ((Get-Content -Raw -LiteralPath $PSCommandPath) -match 'function Install-Imperatorium')
if ($asFile) { exit $code }
if ($code) { Write-Warning "imperatorium install exited with $code" }
