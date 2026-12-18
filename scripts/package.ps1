param([string]$OutputDirectory = 'artifacts/release')

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$encoding = [Console]::OutputEncoding
Push-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
try {
    [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
    $root = $PWD.Path
    $hostLine = rustc -vV | Where-Object { $_ -like 'host: *' }
    if ($LASTEXITCODE -ne 0 -or $hostLine -notmatch '^host: (x86_64-pc-windows-(gnu|msvc))$') {
        throw 'Use an x86_64 Windows Rust toolchain.'
    }
    $triple = $Matches[1]
    $sysroot = rustc --print sysroot
    if ($LASTEXITCODE -ne 0) { throw 'Cannot locate the Rust sysroot.' }
    $metadata = cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read Cargo metadata.' }
    $version = $metadata.packages[0].version
    $target = $metadata.target_directory
    $manifest = [xml](Get-Content -LiteralPath 'src/app.manifest' -Raw)
    if ($manifest.assembly.assemblyIdentity.version -ne "$version.0") {
        throw 'The manifest version does not match Cargo.toml.'
    }

    $cargoHome = if ($env:CARGO_HOME) { [IO.Path]::GetFullPath($env:CARGO_HOME) } else { Join-Path $HOME '.cargo' }
    $paths = [ordered]@{
        home = $HOME
        temp = [IO.Path]::GetTempPath().TrimEnd('\')
        rust = $sysroot
        cargo = $cargoHome
        project = $root
        target = $target
    }
    $flags = foreach ($entry in $paths.GetEnumerator()) {
        "--remap-path-prefix=$($entry.Value)=/$($entry.Key)"
        "--remap-path-prefix=$($entry.Value.Replace('\', '/'))=/$($entry.Key)"
    }
    $array = ConvertTo-Json -Compress -InputObject $flags
    $config = [IO.Path]::GetTempFileName()
    try {
        [IO.File]::WriteAllLines($config, @("[target.$triple]", "rustflags = $array"), [Console]::OutputEncoding)
        cargo --config $config build --release --locked --target $triple --bin YaMusicBinder
        if ($LASTEXITCODE -ne 0) { throw 'Release build failed.' }
    }
    finally {
        Remove-Item -LiteralPath $config
    }

    $exe = Join-Path $target "$triple/release/YaMusicBinder.exe"
    if ((Get-Item -LiteralPath $exe).VersionInfo.ProductVersion -ne $version) {
        throw 'The executable version does not match Cargo.toml.'
    }
    $bytes = [IO.File]::ReadAllBytes($exe)
    $binary = [Text.Encoding]::UTF8.GetString($bytes)
    $wide = [Text.Encoding]::Unicode.GetString($bytes)
    foreach ($path in $paths.Values) {
        foreach ($form in @($path, $path.Replace('\', '/'))) {
            if ($binary.IndexOf($form, [StringComparison]::OrdinalIgnoreCase) -ge 0 -or
                $wide.IndexOf($form, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
                throw 'The binary still contains a local path. Check RUSTFLAGS and CARGO_ENCODED_RUSTFLAGS.'
            }
        }
    }

    $output = (New-Item -ItemType Directory -Force -Path $OutputDirectory).FullName
    $name = "YaMusicBinder-$version-windows-x64.zip"
    $archive = Join-Path $output $name
    Add-Type -AssemblyName System.IO.Compression
    $packedAt = [DateTimeOffset]::Now
    $buffer = [IO.MemoryStream]::new()
    $zip = [IO.Compression.ZipArchive]::new($buffer, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($file in @($exe, "$root\LICENSE", "$root\THIRD-PARTY-NOTICES.txt")) {
            $entry = $zip.CreateEntry([IO.Path]::GetFileName($file))
            $entry.LastWriteTime = $packedAt
            $stream = $entry.Open()
            try {
                $content = [IO.File]::ReadAllBytes($file)
                $stream.Write($content, 0, $content.Length)
            }
            finally {
                $stream.Dispose()
            }
        }
    }
    finally {
        $zip.Dispose()
    }
    [IO.File]::WriteAllBytes($archive, $buffer.ToArray())
    $sha256 = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
    Set-Content -LiteralPath "$archive.sha256" -Value "$sha256  $name" -Encoding Ascii
    foreach ($file in @($archive, "$archive.sha256")) {
        [IO.File]::SetCreationTimeUtc($file, $packedAt.UtcDateTime)
    }
    Write-Output $archive
    Write-Output "$archive.sha256"
}
finally {
    [Console]::OutputEncoding = $encoding
    Pop-Location
}
