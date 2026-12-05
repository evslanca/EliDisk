# EliDisk - monta a distribuicao em .\dist\ (exe + resources\vendor)
Set-ExecutionPolicy -Scope Process -ExecutionPolicy Bypass
$ErrorActionPreference = 'Stop'
$raiz = $PSScriptRoot
Set-Location $raiz

cargo build --release
if ($LASTEXITCODE -ne 0) { throw "cargo build falhou ($LASTEXITCODE)" }

$dist = Join-Path $raiz 'dist'
$vendorDist = Join-Path $dist 'resources\vendor'
New-Item -ItemType Directory -Force -Path $vendorDist | Out-Null

Copy-Item -LiteralPath (Join-Path $raiz 'target\release\elidisk.exe') -Destination (Join-Path $dist 'EliDisk.exe') -Force

# Vendor: usa o que já estiver em dist\resources\vendor ou em resources\vendor
$candidatos = @(
  (Join-Path $raiz 'resources\vendor'),
  $vendorDist
)
$vendorOrigem = $candidatos | Where-Object { Test-Path -LiteralPath (Join-Path $_ 'rclone.exe') } | Select-Object -First 1
if ($vendorOrigem -and ((Resolve-Path -LiteralPath $vendorOrigem).Path -ne (Resolve-Path -LiteralPath $vendorDist).Path)) {
  Copy-Item -LiteralPath (Join-Path $vendorOrigem 'rclone.exe') -Destination $vendorDist -Force
  if (Test-Path -LiteralPath (Join-Path $vendorOrigem 'winfsp.msi')) {
    Copy-Item -LiteralPath (Join-Path $vendorOrigem 'winfsp.msi') -Destination $vendorDist -Force
  }
  if (Test-Path -LiteralPath (Join-Path $vendorOrigem 'LICENSE-winfsp.txt')) {
    Copy-Item -LiteralPath (Join-Path $vendorOrigem 'LICENSE-winfsp.txt') -Destination $vendorDist -Force
  }
  Write-Host "Vendor copiado de: $vendorOrigem"
} elseif ($vendorOrigem) {
  Write-Host "Vendor já presente em: $vendorDist"
} else {
  Write-Warning "rclone.exe nao encontrado nos caminhos esperados - coloque-o em dist\resources\vendor\"
}

Copy-Item -LiteralPath (Join-Path $raiz 'README.md') -Destination (Join-Path $dist 'README.md') -Force
Write-Host "OK: distribuicao em $dist"
Get-ChildItem -LiteralPath $dist -Recurse -File | Select-Object FullName, Length
