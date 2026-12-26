$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot
$release = Join-Path $repo 'dist/release'
$version = '0.4.0-beta.1'

Push-Location $repo
try {
    Push-Location (Join-Path $repo 'asi')
    try {
        cargo test --locked --release
        if ($LASTEXITCODE) { throw 'Cargo tests failed' }
        cargo build --locked --release
        if ($LASTEXITCODE) { throw 'ASI build failed' }
    } finally { Pop-Location }

    & (Join-Path $PSScriptRoot 'notices.ps1')
    if ($LASTEXITCODE) { throw 'License notices failed' }
    dotnet restore (Join-Path $repo 'tests/LauncherTests.csproj') -v:minimal
    if ($LASTEXITCODE) { throw 'Launcher restore failed' }
    dotnet build (Join-Path $repo 'launcher/ZoomerRadio.csproj') -c Release --no-restore -v:minimal
    if ($LASTEXITCODE) { throw 'Launcher build failed' }
    dotnet build (Join-Path $repo 'tests/LauncherTests.csproj') -c Release --no-restore -v:minimal
    if ($LASTEXITCODE) { throw 'Launcher test build failed' }
    $testScratch = Join-Path ([IO.Path]::GetTempPath()) ("ZoomerRadio-" + [guid]::NewGuid().ToString('N'))
    [IO.Directory]::CreateDirectory($testScratch) | Out-Null
    $oldTestOutput = $env:ZOOMER_TEST_OUTPUT
    $oldRustConfig = $env:ZOOMER_LAUNCHER_CONFIG
    try {
        $env:ZOOMER_TEST_OUTPUT = $testScratch
        & (Join-Path $repo 'tests/bin/Release/net48/LauncherTests.exe')
        if ($LASTEXITCODE) { throw 'Launcher tests failed' }
        $env:ZOOMER_LAUNCHER_CONFIG = Join-Path $testScratch 'radio.test.toml'
        Push-Location (Join-Path $repo 'asi')
        try {
            cargo test --locked --release --lib config::tests::launcher_round_trip -- --ignored
            if ($LASTEXITCODE) { throw 'Rust could not read the launcher-written TOML' }
        } finally { Pop-Location }
    } finally {
        $env:ZOOMER_TEST_OUTPUT = $oldTestOutput
        $env:ZOOMER_LAUNCHER_CONFIG = $oldRustConfig
        Remove-Item -LiteralPath $testScratch -Recurse -Force
    }

    if (Test-Path -LiteralPath $release) { Remove-Item -LiteralPath $release -Recurse -Force }
    [IO.Directory]::CreateDirectory($release) | Out-Null
    $launcher = Join-Path $release "ZoomerRadio-$version-win-x64"
    $manual = Join-Path $release "zoomer-radio-mod-$version"
    [IO.Directory]::CreateDirectory($launcher) | Out-Null
    [IO.Directory]::CreateDirectory($manual) | Out-Null
    [IO.Directory]::CreateDirectory((Join-Path $launcher 'assets')) | Out-Null
    [IO.Directory]::CreateDirectory((Join-Path $manual 'docs')) | Out-Null
    Copy-Item (Join-Path $repo 'launcher/bin/Release/net48/ZoomerRadio.exe') $launcher
    Copy-Item (Join-Path $repo 'launcher/bin/Release/net48/ZoomerRadio.exe.config') $launcher
    Copy-Item (Join-Path $repo 'assets/launcher.png') (Join-Path $launcher 'assets')
    Copy-Item (Join-Path $repo 'README.md') $launcher
    Copy-Item (Join-Path $repo 'INSTALL.md') $launcher
    Copy-Item (Join-Path $repo 'BUILD.md') $launcher
    Copy-Item (Join-Path $repo 'docs/USAGE.md') $launcher
    Copy-Item (Join-Path $repo 'radio.toml') $launcher
    Copy-Item (Join-Path $repo 'dist/LICENSES.txt') $launcher
    Copy-Item (Join-Path $repo 'asi/target/release/zoomer_radio.dll') (Join-Path $manual 'zoomer_radio.asi')
    Copy-Item (Join-Path $repo 'radio.toml') $manual
    Copy-Item (Join-Path $repo 'LICENSE') $manual
    Copy-Item (Join-Path $repo 'dist/LICENSES.txt') $manual
    Copy-Item (Join-Path $repo 'INSTALL.md') $manual
    Copy-Item (Join-Path $repo 'docs/USAGE.md') (Join-Path $manual 'docs')

    $launcherZip = Join-Path $release "ZoomerRadio-$version-win-x64.zip"
    $manualZip = Join-Path $release "zoomer-radio-mod-$version.zip"
    Compress-Archive -Path (Join-Path $launcher '*') -DestinationPath $launcherZip -CompressionLevel Optimal
    Compress-Archive -Path (Join-Path $manual '*') -DestinationPath $manualZip -CompressionLevel Optimal
    $lines = foreach ($file in @($launcherZip, $manualZip)) {
        $hash = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  $(Split-Path $file -Leaf)"
    }
    [IO.File]::WriteAllLines((Join-Path $release 'SHA256SUMS.txt'), $lines, [Text.UTF8Encoding]::new($false))
    [IO.File]::WriteAllText((Join-Path $release 'RELEASE.md'), @"
Zoomer Radio $version for Windows x64

- ZoomerRadio-$version-win-x64.zip is the graphical Windows installer and station editor.
- zoomer-radio-mod-$version.zip contains the mod for a manual installation into an ASI loader folder.
- SHA256SUMS.txt lists SHA-256 checksums for both downloads.

The mod and launcher passed automated Rust and Windows installer tests. Runtime compatibility with GTA VI has not been tested in game.
"@, [Text.UTF8Encoding]::new($false))
    Write-Host "Release archives are in $release"
} finally { Pop-Location }
