#Requires -Version 7.0
<#
.SYNOPSIS
Builds and verifies Kestrel for Windows x64.
.DESCRIPTION
Requires an interactive desktop session. The checks use test windows and
do not send requests to model providers.
#>
[CmdletBinding()]
param([switch] $Stage)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
if (-not $IsWindows -or $MyInvocation.InvocationName -eq '.') {
    throw 'Run this script directly from PowerShell 7 on Windows.'
}

function Invoke-KestrelCargo {
    param([string[]] $Arguments)
    & cargo @Arguments
    if ($LASTEXITCODE -ne 0) { throw "cargo $Arguments ($LASTEXITCODE)" }
}

function Test-KestrelDesktop {
    param([string] $Executable)
    $process = Start-Process -FilePath $Executable -ArgumentList '--self-test' -WindowStyle Hidden -PassThru
    try {
        if (-not $process.WaitForExit(90000)) {
            $process.Kill()
            throw 'Kestrel --self-test timed out.'
        }
        if ($process.ExitCode -ne 0) { throw "Kestrel --self-test ($($process.ExitCode))" }
        Write-Host "egui and Win32 overlay OK ($Executable)"
    } finally {
        $process.Dispose()
    }
}

function Write-KestrelNotices {
    param([string] $Destination)
    $json = Invoke-KestrelCargo @('metadata', '--locked', '--offline', '--format-version', '1',
        '--filter-platform', 'x86_64-pc-windows-msvc')
    $metadata = $json | ConvertFrom-Json -AsHashtable
    $packages = $metadata.packages | Where-Object { $_.source } | Sort-Object name, version
    # These published crates omit the workspace-level Apache text. Preserve
    # package-specific notices and reference one shared copy of the license.
    $apache = @(
        'accesskit', 'accesskit_consumer', 'accesskit_windows', 'accesskit_winit',
        'ecolor', 'eframe', 'egui', 'egui-winit', 'egui_glow', 'emath', 'epaint',
        'epaint_default_fonts', 'gl_generator', 'khronos_api', 'profiling'
    )
    $shared = [ordered]@{}
    $licenseDir = Join-Path $PSScriptRoot 'licenses'
    $out = [System.IO.StreamWriter]::new($Destination, $false, [Text.UTF8Encoding]::new($false))
    try {
        $out.WriteLine("Kestrel - Windows x64 - Cargo dependencies including build tools")
        $out.WriteLine("Source code is available for each crate at the versioned URL below.")
        foreach ($package in $packages) {
            $name = $package.name
            $version = $package.version
            $folder = Split-Path -Parent $package.manifest_path
            $files = @(Get-ChildItem -LiteralPath $folder -File |
                Where-Object Name -Match '^(license|licence|copying|notice)' | Sort-Object Name)
            $out.WriteLine()
            $out.WriteLine(('=' * 72))
            $out.WriteLine("$name $version  $($package.license)")
            $out.WriteLine("https://crates.io/api/v1/crates/$name/$version/download")
            if ($package.repository) { $out.WriteLine($package.repository) }
            if (!($files.Name -match '^(license|licence|copying)')) {
                if ($name -in $apache -and $package.license -in @(
                    'Apache-2.0', 'MIT OR Apache-2.0',
                    '(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0'
                )) {
                    $shared['Apache-2.0.txt'] = $true
                    $out.WriteLine('Crate code under Apache-2.0. See Apache-2.0.txt below.')
                } else {
                    $files += Get-Item -LiteralPath (Join-Path $licenseDir "$name.txt") -ErrorAction Stop
                }
            }
            if ($name -in @('accesskit', 'accesskit_consumer', 'accesskit_windows')) {
                $out.WriteLine('Chromium-derived code. Copyright 2018 and 2021 The Chromium Authors. All rights reserved.')
                $out.WriteLine('See AccessKit-Chromium.txt below.')
                $shared['AccessKit-Chromium.txt'] = $true
            }
            if ($name -eq 'accesskit') {
                $out.WriteLine('Geometry derived from kurbo. Copyright 2018 The kurbo Authors.')
            }
            if ($name -in @('gl_generator', 'khronos_api')) {
                $out.WriteLine('Copyright 2015 Brendan Zabarauskas and the gl-rs developers')
            }
            if ($name -eq 'gl_generator') {
                $out.WriteLine('Copyright 2015-2016 Brendan Zabarauskas and the gl-rs developers')
            }
            if ($name -eq 'khronos_api') {
                $out.WriteLine('API registries. Copyright (c) 2013-2018 The Khronos Group Inc.')
                $out.WriteLine('ANGLE extension registries. See ANGLE.txt below.')
                $shared['ANGLE.txt'] = $true
            }
            foreach ($file in $files) {
                $out.WriteLine()
                $out.WriteLine($file.Name)
                $out.WriteLine([IO.File]::ReadAllText($file.FullName))
            }
            if ($name -eq 'epaint_default_fonts') {
                # UFL.txt and OFL.txt omit the copyright lines found in the
                # corresponding TrueType name tables (copyright name ID 0).
                $fontDir = Join-Path $folder 'fonts'
                $fonts = [ordered]@{
                    'Ubuntu-Light.ttf' = @('UFL.txt', 'Copyright 2011 Canonical Ltd.  Licensed under the Ubuntu Font Licence 1.0')
                    'NotoEmoji-Regular.ttf' = @('OFL.txt', 'Copyright 2013 Google Inc. All Rights Reserved.')
                    'Hack-Regular.ttf' = @('Hack-Regular.txt', '')
                    'emoji-icon-font.ttf' = @('emoji-icon-font-mit-license.txt', '')
                }
                $bundled = @(Get-ChildItem -LiteralPath $fontDir -File -Filter '*.ttf' | Select-Object -ExpandProperty Name)
                if (Compare-Object @($fonts.Keys) $bundled) {
                    throw "Review the bundled fonts and notices for $name $version."
                }
                foreach ($entry in $fonts.GetEnumerator()) {
                    $textFile, $copyright = $entry.Value
                    $out.WriteLine()
                    $out.WriteLine("Embedded font $($entry.Key) ($textFile)")
                    if ($copyright) { $out.WriteLine($copyright) }
                    $out.WriteLine([IO.File]::ReadAllText((Join-Path $fontDir $textFile)))
                }
            }
        }
        foreach ($file in $shared.Keys) {
            $out.WriteLine()
            $out.WriteLine(('=' * 72))
            $out.WriteLine($file)
            $out.WriteLine([IO.File]::ReadAllText((Join-Path $licenseDir $file)))
        }
        Write-Host "Listed $($packages.Count) dependencies in THIRD-PARTY-NOTICES.txt"
    } finally {
        $out.Dispose()
    }
}

function Test-KestrelArchive {
    param([string] $Zip, [System.Collections.IDictionary] $Files)
    $archive = [System.IO.Compression.ZipFile]::OpenRead($Zip)
    try {
        if ($archive.Entries.Count -ne $Files.Count) { throw 'The ZIP archive contains an unexpected number of files.' }
        foreach ($name in $Files.Keys) {
            $file = $Files[$name]
            $entry = $archive.GetEntry($name)
            if (!$entry) { throw "Missing file in ZIP archive ($name)" }
            $stream = $entry.Open()
            try {
                $hash = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash
                if ($hash -ne (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash) {
                    throw "File in ZIP archive differs from the original ($name)"
                }
            } finally {
                $stream.Dispose()
            }
        }
    } finally {
        $archive.Dispose()
    }
}

$root = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $root
try {
    if ((rustc -vV) -notcontains 'host: x86_64-pc-windows-msvc') {
        throw 'Use the x86_64-pc-windows-msvc Rust toolchain.'
    }
    $target = Join-Path $root 'target'
    Invoke-KestrelCargo @('fmt', '--all', '--', '--check')
    Invoke-KestrelCargo @('clippy', '--locked', '--workspace', '--all-targets', '--', '-D', 'warnings')
    Invoke-KestrelCargo @('test', '--locked', '--workspace', '--all-targets')
    Invoke-KestrelCargo @('test', '--locked', '-p', 'kestrel-platform', '--lib',
        'windows::fixture::private_window', '--', '--ignored', '--exact')
    # Rust includes file!() and panic locations even in stripped builds.
    # Keep local user names and build directories out of the portable copy.
    $previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
    try {
        $flags = if ($null -ne $previousFlags) { $previousFlags } else {
            ($env:RUSTFLAGS -split '\s+' | Where-Object { $_ }) -join [char]31
        }
        $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
        $env:CARGO_ENCODED_RUSTFLAGS = (@($flags, "--remap-path-prefix=$HOME=/home",
            "--remap-path-prefix=$cargoHome=/cargo", "--remap-path-prefix=$root=/kestrel") |
            Where-Object { $_ }) -join [char]31
        Invoke-KestrelCargo @('build', '--locked', '--release', '--target-dir', $target, '-p', 'kestrel-app')
    } finally {
        $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
    }
    $exe = Join-Path $target 'release/kestrel.exe'
    $bytes = [IO.File]::ReadAllBytes($exe)
    if ([Text.Encoding]::UTF8.GetString($bytes).Contains($HOME, [StringComparison]::OrdinalIgnoreCase)) {
        throw 'The binary still contains the local user profile path.'
    }
    Test-KestrelDesktop $exe
    $dist = if ($Stage) { Join-Path $target 'release-staging' } else { Join-Path $root 'dist' }
    New-Item -Path $dist -ItemType Directory -Force | Out-Null
    $notices = Join-Path $dist 'THIRD-PARTY-NOTICES.txt'
    Write-KestrelNotices $notices
    $portable = Join-Path $dist 'kestrel.exe'
    Copy-Item -LiteralPath $exe -Destination $portable -Force
    Test-KestrelDesktop $portable
    # Keep the documentation links working offline. Only include the public
    # guide and synthetic UI samples, never a developer's local notes.
    $files = [ordered]@{'kestrel.exe' = $portable; 'THIRD-PARTY-NOTICES.txt' = $notices}
    foreach ($name in @('LICENSE', 'README.md', 'SECURITY.md', 'docs/guida-it.md', 'docs/providers.md',
        'docs/assets/banner.svg', 'docs/assets/download.svg', 'docs/assets/hud-drive.png', 'docs/assets/short-confirm.png',
        'docs/assets/settings.png', 'docs/assets/settings-microphone.png', 'docs/assets/overlay.png')) {
        $files[$name] = Join-Path $root $name
    }
    $zip = Join-Path $dist 'Kestrel-windows-x64.zip'
    $temporary = Join-Path $dist ("Kestrel-" + [guid]::NewGuid().ToString('N') + ".zip")
    $package = [IO.Compression.ZipFile]::Open($temporary, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($name in $files.Keys) {
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($package, $files[$name], $name)
        }
    } finally { $package.Dispose() }
    Test-KestrelArchive $temporary $files
    Move-Item -LiteralPath $temporary -Destination $zip -Force
    $hashes = foreach ($file in @($portable, $zip)) {
        $hash = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  $(Split-Path -Leaf $file)"
    }
    $hashes | Set-Content -LiteralPath (Join-Path $dist 'SHA256SUMS.txt') -Encoding ascii
    $hashes
} finally {
    Pop-Location
}
