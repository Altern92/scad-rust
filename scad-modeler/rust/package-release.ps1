param(
    [Parameter(Mandatory)] [string] $Binary,
    [Parameter(Mandatory)] [ValidateSet('windows-x64', 'linux-x64')] [string] $Platform,
    [Parameter(Mandatory)] [string] $Destination
)

$ErrorActionPreference = 'Stop'
$binaryPath = (Resolve-Path -LiteralPath $Binary).Path
$stream = [IO.File]::OpenRead($binaryPath)
$reader = [IO.BinaryReader]::new($stream)
try {
    $header = $reader.ReadBytes(64)
    if ($header.Length -ne 64) { throw "The executable is truncated: $binaryPath" }
    if ($Platform -eq 'windows-x64') {
        $pe = [BitConverter]::ToUInt32($header, 60)
        if ($header[0] -ne 0x4D -or $header[1] -ne 0x5A -or
            $pe -lt 64 -or $pe -gt ($stream.Length - 6)) {
            throw 'The Windows package requires a PE x64 executable'
        }
        $stream.Position = $pe
        if ($reader.ReadUInt32() -ne 0x00004550 -or $reader.ReadUInt16() -ne 0x8664) {
            throw 'The Windows package requires a PE x64 executable'
        }
    } elseif ([BitConverter]::ToUInt32($header, 0) -ne 0x464C457F -or
              $header[4] -ne 2 -or $header[5] -ne 1 -or
              [BitConverter]::ToUInt16($header, 18) -ne 62) {
        throw 'The Linux package requires an ELF x64 executable'
    }
} finally {
    $reader.Dispose()
}

$skill = Split-Path -Parent $PSScriptRoot
$version = (Select-String -LiteralPath (Join-Path $PSScriptRoot 'crates/scad-check/Cargo.toml') -Pattern '^version = "([^"]+)"$').Matches.Groups[1].Value
if ($version -notmatch '^[0-9]+\.[0-9]+\.[0-9]+([+-][A-Za-z0-9.-]+)?$') {
    throw 'Cannot determine the scad-check release version'
}

$destinationPath = (New-Item -ItemType Directory -Force -Path $Destination).FullName
$tempRoot = (Resolve-Path -LiteralPath ([IO.Path]::GetTempPath())).Path
$stage = New-Item -ItemType Directory -Path (Join-Path $tempRoot ("scad-package-" + [Guid]::NewGuid().ToString('N')))
$rootName = "scad-check-$version-$Platform"
try {
    $root = Join-Path $stage.FullName $rootName
    $bin = (New-Item -ItemType Directory -Path (Join-Path $root 'bin') -Force).FullName
    $name = if ($Platform -eq 'windows-x64') { 'scad-check.exe' } else { 'scad-check' }
    Copy-Item -LiteralPath $binaryPath -Destination (Join-Path $bin $name)
    if ($Platform -eq 'linux-x64') {
        & chmod +x (Join-Path $bin $name)
        if ($LASTEXITCODE -ne 0) { throw 'chmod could not set the Linux executable mode' }
    }
    foreach ($directory in @('references', 'templates')) {
        Copy-Item -LiteralPath (Join-Path $skill $directory) -Destination (Join-Path $root $directory) -Recurse
    }
    Copy-Item -LiteralPath (Join-Path $skill 'rules_manifest.yaml') -Destination $root
    $license = Join-Path (Split-Path -Parent $skill) 'LICENSE'
    if (Test-Path -LiteralPath $license -PathType Leaf) {
        Copy-Item -LiteralPath $license -Destination $root
    }
    $archive = Join-Path $destinationPath "$rootName.tar.gz"
    & tar -czf $archive -C $stage.FullName $rootName
    if ($LASTEXITCODE -ne 0) { throw 'tar could not create the release archive' }
    $hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
    [IO.File]::WriteAllText("$archive.sha256", "$hash  $rootName.tar.gz`n", [Text.UTF8Encoding]::new($false))
    Write-Output $archive
} finally {
    $resolved = (Resolve-Path -LiteralPath $stage.FullName).Path
    if ((Split-Path -Parent $resolved) -eq $tempRoot -and (Split-Path -Leaf $resolved).StartsWith('scad-package-')) {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
