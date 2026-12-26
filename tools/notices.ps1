$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Push-Location "$root\asi"
try {
    $metadata = cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc
    if ($LASTEXITCODE) { throw 'cargo metadata failed' }
    $packages = ($metadata | ConvertFrom-Json).packages
} finally { Pop-Location }

$text = [Text.StringBuilder]::new()
[void]$text.AppendLine("Zoomer Radio, based on GTA-VI-Spotify-Radio and Yandex Music Radio")
[void]$text.AppendLine([IO.File]::ReadAllText("$root\LICENSE"))
[void]$text.AppendLine("Unmodified Symphonia crates by Philip Deljanov (MPL-2.0). Source: https://github.com/pdeljanov/Symphonia/tree/v0.5.5")
[void]$text.AppendLine([IO.File]::ReadAllText("$root\licenses\MPL-2.0.txt"))
$licenses = @{}
foreach ($p in ($packages | Sort-Object name, version)) {
    if ($p.name -eq 'zoomer_radio') { continue }
    $label = "$($p.name) $($p.version)"
    [void]$text.AppendLine("$label  $($p.license)  https://crates.io/crates/$($p.name)/$($p.version)")
    $dir = Split-Path $p.manifest_path
    $files = Get-ChildItem -LiteralPath $dir -File | Where-Object { $_.Name -match '^(LICENSE|COPYING|NOTICE|COPYRIGHT)' }
    if (!$files -and $p.license -ne 'MPL-2.0') { throw "License not found for $label" }
    foreach ($file in $files) {
        $body = [IO.File]::ReadAllText($file.FullName).Trim()
        $licenses[$body] += "$label / $($file.Name)" + [Environment]::NewLine
    }
}
foreach ($key in ($licenses.Keys | Sort-Object { $licenses[$_] })) {
    [void]$text.AppendLine().AppendLine($licenses[$key]).AppendLine($key)
}
[IO.Directory]::CreateDirectory("$root\dist") | Out-Null
[IO.File]::WriteAllText("$root\dist\LICENSES.txt", $text.ToString(), [Text.UTF8Encoding]::new($false))
