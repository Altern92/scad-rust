$ErrorActionPreference = "Stop"
$Expected = "scad-check 2.1.0"
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
$Bin = $null
$Target = Join-Path $HOME ".claude\skills"
$Replace = $false
$Sha256 = $null
$Arguments = @($args)
for ($i = 0; $i -lt $Arguments.Count; $i++) {
    switch ($Arguments[$i]) {
        "-Bin" {
            if (($i + 1) -ge $Arguments.Count) { [Console]::Error.WriteLine("Usage: install.ps1 -Bin PATH [-Target DIR] [-Replace] [-Sha256 HEX]"); exit 2 }
            $Bin = $Arguments[++$i]
        }
        "-Target" {
            if (($i + 1) -ge $Arguments.Count) { [Console]::Error.WriteLine("Usage: install.ps1 -Bin PATH [-Target DIR] [-Replace] [-Sha256 HEX]"); exit 2 }
            $Target = $Arguments[++$i]
        }
        "-Replace" { $Replace = $true }
        "-Sha256" {
            if (($i + 1) -ge $Arguments.Count) { [Console]::Error.WriteLine("Usage: install.ps1 -Bin PATH [-Sha256 HEX]"); exit 2 }
            $Sha256 = $Arguments[++$i]
        }
        "-h" { Write-Output "Usage: install.ps1 -Bin PATH [-Target DIR] [-Replace] [-Sha256 HEX]"; exit 0 }
        "-Help" { Write-Output "Usage: install.ps1 -Bin PATH [-Target DIR] [-Replace] [-Sha256 HEX]"; exit 0 }
        default { [Console]::Error.WriteLine("Unknown argument: $($Arguments[$i])"); [Console]::Error.WriteLine("Usage: install.ps1 -Bin PATH [-Target DIR] [-Replace] [-Sha256 HEX]"); exit 2 }
    }
}
$Skills = @("openscad-cad", "scad-modeler", "openscad-organic")
$Stage = $null
$Installed = New-Object System.Collections.ArrayList
$BackedUp = New-Object System.Collections.ArrayList
$AddedShared = New-Object System.Collections.ArrayList

function Copy-SkillTree([string]$Source, [string]$Destination, [bool]$Top = $false) {
    New-Item -ItemType Directory -Path $Destination -Force | Out-Null
    foreach ($entry in Get-ChildItem -LiteralPath $Source -Force) {
        # Like install.sh: only the skill's own top-level rust/, target/ and bin/ are left out.
        if ($Top -and $entry.PSIsContainer -and $entry.Name -in @("rust", "target", "bin", ".git")) {
            continue
        }
        $to = Join-Path $Destination $entry.Name
        if ($entry.PSIsContainer) {
            Copy-SkillTree $entry.FullName $to
        } else {
            Copy-Item -LiteralPath $entry.FullName -Destination $to -Force
        }
    }
}

try {
    if ([string]::IsNullOrWhiteSpace($Bin)) {
        [Console]::Error.WriteLine("Usage: install.ps1 -Bin PATH [-Target DIR] [-Replace] [-Sha256 HEX]")
        exit 2
    }
    if (-not (Test-Path -LiteralPath $Bin -PathType Leaf)) {
        throw "binary does not exist: $Bin"
    }
    if ($null -ne $Sha256) {
        $actual = (Get-FileHash -LiteralPath $Bin -Algorithm SHA256).Hash
        if ($actual -cne $Sha256.ToUpperInvariant()) { throw "binary SHA-256 mismatch" }
    }
    try {
        $Version = (& $Bin --version 2>$null | Out-String).Trim()
        if ($LASTEXITCODE -ne 0) { throw "binary failed --version" }
    } catch {
        throw "binary failed --version"
    }
    if ($Version -cne $Expected) {
        throw "expected $Expected, got: $Version"
    }

    foreach ($name in $Skills) {
        if (-not (Test-Path -LiteralPath (Join-Path $Root "$name\SKILL.md") -PathType Leaf)) {
            throw "missing $name/SKILL.md"
        }
    }

    New-Item -ItemType Directory -Path $Target -Force | Out-Null
    $Target = (Resolve-Path -LiteralPath $Target).Path
    foreach ($name in $Skills) {
        $destination = Join-Path $Target $name
        if ((Test-Path -LiteralPath $destination) -and -not $Replace) {
            throw "$destination already exists; choose another -Target or pass -Replace"
        }
    }
    $incident = Join-Path $Target "INCIDENTS.json"
    $references = Join-Path $Target "references"
    $retrieval = Join-Path $references "retrieval.md"
    if ((Test-Path -LiteralPath $incident) -and -not (Test-Path -LiteralPath $incident -PathType Leaf)) {
        throw "shared INCIDENTS.json destination exists and is not a regular file"
    }
    if ((Test-Path -LiteralPath $references) -and -not (Test-Path -LiteralPath $references -PathType Container)) {
        throw "shared references destination exists and is not a directory"
    }
    if ((Test-Path -LiteralPath $retrieval) -and -not (Test-Path -LiteralPath $retrieval -PathType Leaf)) {
        throw "shared retrieval.md destination exists and is not a regular file"
    }
    if ([IO.Path]::GetFileName($Bin) -cne "scad-check.exe") {
        throw "binary basename must be scad-check.exe"
    }

    $Stage = Join-Path $Target (".scad-rust-install." + [Guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Path $Stage | Out-Null
    foreach ($name in $Skills) {
        Copy-SkillTree (Join-Path $Root $name) (Join-Path $Stage $name) $true
    }
    $binaryDir = Join-Path $Stage "scad-modeler\bin"
    New-Item -ItemType Directory -Path $binaryDir -Force | Out-Null
    Copy-Item -LiteralPath $Bin -Destination (Join-Path $binaryDir "scad-check.exe")
    $stageIncident = Join-Path $Stage "INCIDENTS.json"
    Copy-Item -LiteralPath (Join-Path $Root "INCIDENTS.json") -Destination $stageIncident
    $stageRetrieval = Join-Path $Stage "references\retrieval.md"
    if (Test-Path -LiteralPath (Join-Path $Root "references\retrieval.md") -PathType Leaf) {
        New-Item -ItemType Directory -Path (Split-Path -Parent $stageRetrieval) -Force | Out-Null
        Copy-Item -LiteralPath (Join-Path $Root "references\retrieval.md") -Destination $stageRetrieval
    }
    $backup = Join-Path $Stage "backup"
    New-Item -ItemType Directory -Path $backup | Out-Null

    foreach ($name in $Skills) {
        $destination = Join-Path $Target $name
        if (Test-Path -LiteralPath $destination) {
            Move-Item -LiteralPath $destination -Destination (Join-Path $backup $name)
            [void]$BackedUp.Add($name)
        }
    }
    foreach ($name in $Skills) {
        Move-Item -LiteralPath (Join-Path $Stage $name) -Destination (Join-Path $Target $name)
        [void]$Installed.Add($name)
    }
    if (-not (Test-Path -LiteralPath $incident)) {
        [void]$AddedShared.Add($incident)
        Copy-Item -LiteralPath $stageIncident -Destination $incident
    }
    if ((Test-Path -LiteralPath $stageRetrieval -PathType Leaf) -and -not (Test-Path -LiteralPath $retrieval)) {
        New-Item -ItemType Directory -Path $references -Force | Out-Null
        [void]$AddedShared.Add($retrieval)
        Copy-Item -LiteralPath $stageRetrieval -Destination $retrieval
    }
    Remove-Item -LiteralPath $Stage -Recurse -Force
    $Stage = $null
    Write-Output "Installed $Version skills into $Target"
    exit 0
} catch {
    $failure = $_.Exception.Message
    if ($null -ne $Stage -and (Test-Path -LiteralPath $Stage)) {
        foreach ($path in $AddedShared) {
            if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Force }
        }
        $installedNames = @($Installed)
        [array]::Reverse($installedNames)
        foreach ($name in $installedNames) {
            $destination = Join-Path $Target $name
            if (Test-Path -LiteralPath $destination) { Remove-Item -LiteralPath $destination -Recurse -Force }
        }
        $backedUpNames = @($BackedUp)
        [array]::Reverse($backedUpNames)
        foreach ($name in $backedUpNames) {
            $saved = Join-Path $Stage "backup\$name"
            if (Test-Path -LiteralPath $saved) { Move-Item -LiteralPath $saved -Destination (Join-Path $Target $name) }
        }
        Remove-Item -LiteralPath $Stage -Recurse -Force -ErrorAction SilentlyContinue
    }
    [Console]::Error.WriteLine("ERROR: $failure")
    exit 1
}
