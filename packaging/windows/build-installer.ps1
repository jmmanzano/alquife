# Builds dist/alquife-windows-x86_64-setup.exe from target/release/alquife.exe with Inno Setup
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/../.."

$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$compiler = Get-Command ISCC.exe -ErrorAction SilentlyContinue
$iscc = if ($compiler) { $compiler.Source } else { Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe' }
if (-not (Test-Path -LiteralPath $iscc)) { throw 'Inno Setup compiler not found' }

& $iscc /Qp "/DAppVersion=$version" packaging\windows\alquife.iss
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed with code $LASTEXITCODE" }
