[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$manifest = Get-Content -LiteralPath (Join-Path $root 'Cargo.toml') -Raw -Encoding utf8
$version = [regex]::Match($manifest, '(?m)^version = "([0-9]+\.[0-9]+\.[0-9]+)"').Groups[1].Value
if (-not $version) { throw 'No package version found in Cargo.toml.' }

$log = Get-Content -LiteralPath (Join-Path $root 'CHANGELOG.md') -Raw -Encoding utf8
$entries = [regex]::Matches($log, '(?m)^## \[(\d+\.\d+\.\d+)\] - \d{4}-\d{2}-\d{2}\s*$')
$versions = @($entries | ForEach-Object { $_.Groups[1].Value })
if ($versions[0] -ne $version) { throw "Expected first version in CHANGELOG.md to be $version." }
if (@($versions | Select-Object -Unique).Count -ne $versions.Count) { throw 'Duplicate CHANGELOG version.' }

$notes = Join-Path $root 'docs/releases'
foreach ($number in $versions) {
    # The first two versions predate standalone release notes.
    if ($number -in '0.1.0', '0.2.0') { continue }
    $file = Join-Path $notes "RELEASE-NOTES-$number.md"
    if (!(Test-Path -LiteralPath $file -PathType Leaf) -or
        (Get-Content -LiteralPath $file -TotalCount 1 -Encoding utf8) -ne "# Xmouse $number") {
        throw "Missing or mismatched release notes: $file"
    }
}
foreach ($note in Get-ChildItem -LiteralPath $notes -Filter 'RELEASE-NOTES-*.md' -File) {
    if (($note.BaseName -replace '^RELEASE-NOTES-', '') -notin $versions) {
        throw "Release notes without a matching CHANGELOG entry: $($note.Name)"
    }
}

$todo = Get-Content -LiteralPath (Join-Path $root 'TODO.md') -Raw -Encoding utf8
$ids = @([regex]::Matches($todo, '(?m)^\| ([A-Z]+-\d+) \|') | ForEach-Object { $_.Groups[1].Value })
if (@($ids | Select-Object -Unique).Count -ne $ids.Count) { throw 'Duplicate TODO ID.' }

# Check relative Markdown links without network access or generated delivery files.
$documents = @(Get-ChildItem -LiteralPath $root -File -Filter '*.md')
$documents += Get-ChildItem -LiteralPath (Join-Path $root 'docs') -File -Recurse -Filter '*.md'
foreach ($file in $documents) {
    $body = Get-Content -LiteralPath $file.FullName -Raw -Encoding utf8
    foreach ($link in [regex]::Matches($body, '\]\(([^)]+)\)')) {
        $target = $link.Groups[1].Value
        if ($target -match '^(?:[a-z]+:|#)') { continue }
        $relative = [Uri]::UnescapeDataString(($target -split '[?#]', 2)[0])
        if (!(Test-Path -LiteralPath (Join-Path $file.DirectoryName $relative))) {
            throw "Broken link in $($file.FullName): $target"
        }
    }
}
Write-Host "Documentation OK: $version, $($versions.Count) versions, $($ids.Count) TODOs, $($documents.Count) documents."
