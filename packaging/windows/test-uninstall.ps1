# Checks that uninstall.bat only removes the settings when asked to.
# Works on a temporary folder, not on the Alquife installed on this computer.
$ErrorActionPreference = 'Stop'
$root = Join-Path $env:TEMP "alquife-uninstall-$PID"
$app = Join-Path $root 'Alquife'
$program = 'alquife.exe', 'alquife-gui.exe', 'alquife.ico', 'LICENSE', 'THIRD-PARTY-LICENSES.txt', 'ffmpeg\bin\ffmpeg.exe'
$settings = 'config.toml', 'queue.json', 'themes\mine.toml', 'skins\mine.wsz', 'equalizer\mine.toml'

function Uninstall([string[]]$answers) {
    foreach ($file in $program + $settings) {
        New-Item -ItemType File -Force -Path (Join-Path $app $file) | Out-Null
    }
    Set-Content -Encoding ascii -Path "$root\answers.txt" -Value $answers
    cmd /d /c "`"$PSScriptRoot\uninstall.bat`" < `"$root\answers.txt`"" | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "uninstall.bat failed with code $LASTEXITCODE" }
}
function AssertFiles($files, [bool]$expected, $message) {
    foreach ($file in $files) {
        if ((Test-Path (Join-Path $app $file)) -ne $expected) { throw "${message}: $file" }
    }
}

$previous = $env:LOCALAPPDATA, $env:APPDATA, $env:USERPROFILE
try {
    New-Item -ItemType Directory -Force -Path $root | Out-Null
    $env:LOCALAPPDATA = $env:APPDATA = $env:USERPROFILE = $root

    Uninstall 'N'
    AssertFiles ($program + $settings) $true 'Removed after cancelling'
    Uninstall 'Y', 'N'
    AssertFiles $program $false 'Not removed'
    AssertFiles $settings $true 'Settings lost after asking to keep them'
    Uninstall 'Y', ''
    AssertFiles $settings $true 'Settings lost without an answer'
    Uninstall 'Y', 'Y'
    if (Test-Path $app) { throw 'The folder is still there after asking to remove everything' }
} finally {
    $env:LOCALAPPDATA, $env:APPDATA, $env:USERPROFILE = $previous
    Remove-Item $root -Recurse -Force -ErrorAction SilentlyContinue
}
Write-Host 'uninstall.bat works'
