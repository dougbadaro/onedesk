[CmdletBinding()]
param(
    [Parameter(Mandatory)] [ValidatePattern('^\d+\.\d+\.\d+$')] [string]$Version,
    [string]$Vpk = 'vpk',
    [string]$Executable = (Join-Path $PSScriptRoot '..\target\release\onedesk.exe'),
    [string]$OutputDirectory = (Join-Path $PSScriptRoot "..\target\velopack\$Version")
)

$ErrorActionPreference = 'Stop'
$packageId = 'OneDesk.DougBadaro'
$manifest = Join-Path $PSScriptRoot '..\Cargo.toml'
$manifestVersion = Select-String -LiteralPath $manifest -Pattern '^version = "([0-9.]+)"$' | Select-Object -First 1
if (-not $manifestVersion -or $manifestVersion.Matches[0].Groups[1].Value -ne $Version) {
    throw "A versão $Version deve coincidir com Cargo.toml."
}
$binary = (Get-Item -LiteralPath $Executable).FullName
$icon = (Get-Item -LiteralPath (Join-Path $PSScriptRoot '..\assets\windows\onedesk.ico')).FullName
$packDir = (New-Item -ItemType Directory -Force -Path (Join-Path $OutputDirectory 'app')).FullName
$dist = (New-Item -ItemType Directory -Force -Path (Join-Path $OutputDirectory 'release')).FullName
Copy-Item -LiteralPath $binary -Destination (Join-Path $packDir 'OneDesk.exe') -Force

& $Vpk pack --packId $packageId --packVersion $Version --packDir $packDir --mainExe OneDesk.exe `
    --packTitle OneDesk --icon $icon --outputDir $dist --delta None --shortcuts StartMenuRoot --runtime win-x64 --framework webview2
if ($LASTEXITCODE -ne 0) { throw "Velopack falhou com código $LASTEXITCODE." }

$stableSetup = Join-Path $dist 'OneDesk-Setup.exe'
$generatedSetup = Join-Path $dist "$packageId-win-Setup.exe"
if (Test-Path -LiteralPath $generatedSetup -PathType Leaf) {
    Copy-Item -LiteralPath $generatedSetup -Destination $stableSetup -Force
}
Get-Item -LiteralPath $stableSetup | Out-Null
$index = Join-Path $dist 'releases.win.json'
$package = Get-Item -LiteralPath (Join-Path $dist "$packageId-$Version-full.nupkg")
$feed = Get-Content -LiteralPath $index -Raw | ConvertFrom-Json
$asset = @($feed.Assets | Where-Object FileName -eq $package.Name)
if ($asset.Count -ne 1 -or $asset[0].PackageId -ne $packageId -or $asset[0].Version -ne $Version -or $asset[0].Size -ne $package.Length -or $asset[0].SHA256 -ne (Get-FileHash -LiteralPath $package.FullName -Algorithm SHA256).Hash) {
    throw 'O índice de atualização não corresponde ao pacote produzido.'
}
