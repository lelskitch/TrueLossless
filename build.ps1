# Builds TrueLossless -> dist\TrueLossless.exe
#   .\build.ps1              gentle: half the CPU threads, low priority, doesn't hang
#   .\build.ps1 -FullSpeed   everything at once, quicker but the computer may crawl or freeze
#   .\build.ps1 -Jobs 2      pick the number of parallel compile jobs yourself
# Needs Rust (rustup, MSVC toolchain). The first build downloads the libraries from crates.io.

[CmdletBinding()]
param(
    [int]$Jobs = 0,
    [switch]$FullSpeed
)

$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host 'Rust is not installed (no "cargo" found). Get it from https://rustup.rs then run this again.'
    exit 1
}

$threads = [Environment]::ProcessorCount
if ($Jobs -le 0) {
    $Jobs = if ($FullSpeed) { $threads } else { [Math]::Max(1, [int][Math]::Floor($threads / 2)) }
}

$me = [System.Diagnostics.Process]::GetCurrentProcess()
$oldPriority = $me.PriorityClass
# compiler processes inherit this, so everything else on the PC goes first
# (already at Idle? leave it there)
if (-not $FullSpeed -and $oldPriority -ne 'Idle') { $me.PriorityClass = 'BelowNormal' }

# keep this computer's folder names (and your user name) out of the finished exe
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$flags = @(
    '-C', 'target-feature=+crt-static',
    "--remap-path-prefix=$cargoHome=cargo",
    "--remap-path-prefix=$root=."
)
$oldFlags = $env:CARGO_ENCODED_RUSTFLAGS
# unit separator, so folders with spaces survive
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f

try {
    Write-Host "Building with $Jobs job(s)..."
    Push-Location $root
    try {
        # cargo chats on stderr, PowerShell 5 can mistake that for a crash if output is redirected
        $ErrorActionPreference = 'Continue'
        cargo build --release -j $Jobs --bin TrueLossless
        $ErrorActionPreference = 'Stop'
        if ($LASTEXITCODE -ne 0) { throw "cargo failed with exit code $LASTEXITCODE" }
    }
    finally { Pop-Location }

    $dist = Join-Path $root 'dist'
    New-Item -ItemType Directory -Force $dist | Out-Null
    Copy-Item (Join-Path $root 'target\release\TrueLossless.exe') $dist -Force
    foreach ($doc in 'LICENSE', 'THIRD_PARTY.md') {
        $path = Join-Path $root $doc
        if (Test-Path $path) { Copy-Item $path $dist -Force }
    }
    Write-Host "Done: $(Join-Path $dist 'TrueLossless.exe')"
}
finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $oldFlags
    $me.PriorityClass = $oldPriority
}
