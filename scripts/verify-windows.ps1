# Run in Windows PowerShell as the same user who installed Codex.
# Default: inspect prerequisites only. -Preview: test, then start synthetic UI.
[CmdletBinding()]
param([switch]$Preview)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$target = 'x86_64-pc-windows-msvc'

function Test-WindowsDesktop {
    if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) {
        throw 'Run this script inside the Windows x64 desktop, not on the Mac.'
    }
    $cpu = Get-CimInstance -ClassName Win32_Processor | Select-Object -First 1
    if ($cpu.Architecture -ne 9 -or -not [Environment]::Is64BitProcess) {
        throw 'Use an x64 Cloud PC and 64-bit Windows PowerShell.'
    }
    if (Test-Path Env:CODEX_HOME) {
        throw 'Use a clean test session without a custom CODEX_HOME.'
    }
    $packages = @(Get-AppxPackage -Name OpenAI.Codex -PackageTypeFilter Main)
    if ($packages.Count -ne 1) {
        throw 'Install the Microsoft Store version of Codex for this Windows user.'
    }
    $pkg = $packages[0]
    if ($pkg.PackageFamilyName -ne 'OpenAI.Codex_2p2nqsd0c76g0' -or
        $pkg.SignatureKind -ne 'Store' -or $pkg.IsDevelopmentMode -or $pkg.Status -ne 'Ok') {
        throw 'The registered Codex package is not a healthy Store installation.'
    }
    $app = Join-Path $pkg.InstallLocation 'app'
    $desktop = @('ChatGPT.exe', 'Codex.exe' | Where-Object {
        Test-Path -LiteralPath (Join-Path $app $_) -PathType Leaf
    })
    if ($desktop.Count -ne 1 -or
        -not (Test-Path -LiteralPath (Join-Path $app 'resources\codex.exe') -PathType Leaf)) {
        throw 'Expected one supported desktop executable and its bundled CLI.'
    }
    Write-Host "Store package $($pkg.Version) and executable layout found."
}

function Invoke-CheckedCargo {
    param([string[]]$Arguments)
    & cargo.exe @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "Cargo failed during $($Arguments[0]). See the first error above."
    }
}

Push-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
try {
    Test-WindowsDesktop
    if (-not (Get-Command rustc.exe -ErrorAction SilentlyContinue) -or
        -not (Get-Command cargo.exe -ErrorAction SilentlyContinue)) {
        throw 'Install Rust x64 MSVC, C++ Build Tools and Windows SDK, then reopen PowerShell.'
    }
    $info = & rustc.exe -vV
    if ($LASTEXITCODE -ne 0 -or $info -notcontains "host: $target") {
        throw "Select a Rust toolchain with host $target."
    }
    Write-Host "Rust host $target found. Building will check the linker and SDK."
    if (-not $Preview) {
        Write-Host 'Next: .\scripts\verify-windows.ps1 -Preview'
        return
    }

    $common = @('--locked', '--target', $target)
    Invoke-CheckedCargo (@('clippy', '--workspace', '--all-targets') + $common + @('--', '-D', 'warnings'))
    Invoke-CheckedCargo (@('test', '--workspace') + $common)
    # A misspelled or renamed filter can return success with zero tests.
    $probe = 'platform::windows::tests::store_cli_reads_a_disposable_empty_login'
    $result = Invoke-CheckedCargo (@('test', '--lib') + $common +
        @('--', '--ignored', '--exact', $probe, '--format', 'pretty', '--color', 'never'))
    $result | Out-Host
    if ($result -notcontains "test $probe ... ok") {
        throw 'The isolated Store CLI test did not report success.'
    }
    Write-Host 'Opening preview with sample accounts only. Quit with Ctrl+Q.'
    Invoke-CheckedCargo (@('run') + $common + @('--', '--preview'))
    Write-Host 'Check the real A-B-A switch separately. See docs/windows.md.'
}
finally {
    Pop-Location
}
