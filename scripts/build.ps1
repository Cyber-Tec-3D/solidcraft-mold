# Builds the plugin into dist\<id>\, the package folder, and dist\<id>.zip, the file you install
# and release. The zip holds the package without its tests. <id> is plugin.json's "id".
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

$id = (Get-Content plugin.json -Raw | ConvertFrom-Json).id
if (-not $id) { throw 'plugin.json has no "id"' }

cargo build --release --target wasm32-unknown-unknown
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$package = Join-Path dist $id
Remove-Item -Recurse -Force $package, "$package.zip" -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $package | Out-Null
wasm-tools component new target/wasm32-unknown-unknown/release/plugin.wasm -o (Join-Path $package plugin.wasm)
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
# The package's plugin.json without the indentation, which is a third of the file: SolidCraft
# refuses a manifest over 128 KiB. Each line's leading spaces and the line breaks go; JSON
# strings never hold a raw line break, so no text changes. plugin.json in the repo stays as it is.
$utf8 = New-Object System.Text.UTF8Encoding $false
$lines = [System.IO.File]::ReadAllLines((Resolve-Path plugin.json), $utf8)
$compact = ($lines | ForEach-Object { $_.TrimStart() }) -join ''
[System.IO.File]::WriteAllText((Join-Path (Resolve-Path $package) plugin.json), $compact, $utf8)
$size = (Get-Item (Join-Path $package plugin.json)).Length
Write-Output "plugin.json in the package: $size bytes (SolidCraft takes 131072 at most)"
Copy-Item -Recurse tests $package
# Files plugin.json refers to, such as icons, go in assets\ and ship in the zip.
if (Test-Path assets) { Copy-Item -Recurse assets $package }
# The licenses of the code we use have to go with every copy.
Copy-Item THIRD_PARTY_NOTICES.md $package
# Not Compress-Archive: Windows PowerShell 5.1 writes backslashes into the entry names, and
# SolidCraft refuses a .zip with a backslash in a path.
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$root = (Resolve-Path $package).Path
$zip = [System.IO.Compression.ZipFile]::Open("$((Get-Location).Path)\$package.zip", 'Create')
try {
  Get-ChildItem $root -Recurse -File | Where-Object { $_.FullName.Substring($root.Length + 1) -notlike 'tests\*' } | ForEach-Object {
    $name = $_.FullName.Substring($root.Length + 1).Replace('\', '/')
    [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $_.FullName, $name)
  }
} finally { $zip.Dispose() }

Write-Output "Built $package\ and $package.zip"
