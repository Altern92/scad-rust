param(
    [Parameter(Mandatory)] [string] $Archive,
    [string] $Destination = (Join-Path $env:LOCALAPPDATA 'scad-check')
)

$ErrorActionPreference = 'Stop'
$archivePath = (Resolve-Path -LiteralPath $Archive).Path
$archiveName = Split-Path -Leaf $archivePath
$package = $archiveName -replace '\.tar\.gz$', ''
if ($package -notmatch '^scad-check-[0-9]+\.[0-9]+\.[0-9]+(?:[+-][A-Za-z0-9.-]+)?-windows-x64$') {
    throw "Expected a scad-check Windows x64 release archive, got $archiveName"
}

$checksum = (Get-Content -LiteralPath "$archivePath.sha256" -Raw).Trim()
if ($checksum -notmatch ('^([a-fA-F0-9]{64})  ' + [regex]::Escape($archiveName) + '$') -or
    (Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash -ne $Matches[1]) {
    throw "Checksum verification failed for $archiveName"
}

$root = (New-Item -ItemType Directory -Force -Path $Destination).FullName
$installed = Join-Path $root $package
if (Test-Path -LiteralPath $installed) {
    throw "Release directory already exists: $installed"
}

$entries = & tar -tf $archivePath
if ($LASTEXITCODE -ne 0 -or !$entries) {
    throw "Cannot read $archiveName"
}
$details = & tar -tvf $archivePath
if ($LASTEXITCODE -ne 0 -or @($details).Count -ne @($entries).Count -or
    @($details | Where-Object { $_ -notmatch '^[-d]' }).Count) {
    throw "Archive contains unsupported entries: $archiveName"
}
$packagePath = [regex]::Escape($package)
foreach ($entry in $entries) {
    if ($entry -notmatch "^$packagePath(/[^:]*|)$" -or $entry -match '(^|/)\.\.(/|$)|\\') {
        throw "Unexpected path in archive: $entry"
    }
}

$staging = (New-Item -ItemType Directory -Path (Join-Path $root ('.extract-' + [Guid]::NewGuid().ToString('N')))).FullName
try {
    & tar -xf $archivePath -C $staging
    if ($LASTEXITCODE -ne 0) { throw "Cannot extract $archiveName" }
    $expanded = Join-Path $staging $package
    $executable = Join-Path $expanded 'bin/scad-check.exe'
    if (!(Test-Path -LiteralPath $executable -PathType Leaf) -or
        !(Test-Path -LiteralPath (Join-Path $expanded 'rules_manifest.yaml') -PathType Leaf)) {
        throw "Missing runtime files in $archiveName"
    }
    [IO.Directory]::Move($expanded, $installed)
} finally {
    $resolved = (Resolve-Path -LiteralPath $staging).Path
    if ((Split-Path -Parent $resolved) -eq $root -and (Split-Path -Leaf $resolved).StartsWith('.extract-')) {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}

Write-Output (Join-Path $installed 'bin/scad-check.exe')
