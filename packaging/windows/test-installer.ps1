# Installs, checks and uninstalls dist/alquife-windows-x86_64-setup.exe.
# Meant for the CI: it replaces and then removes any Alquife installed on this computer.
$ErrorActionPreference = 'Stop'
$setup = (Resolve-Path "$PSScriptRoot/../../dist/alquife-windows-x86_64-setup.exe").Path
$app = Join-Path $env:LOCALAPPDATA 'Programs\Alquife'
$log = Join-Path $env:TEMP 'alquife-setup.log'

function Assert($condition, $message) {
    if (-not $condition) {
        if (Test-Path $log) { Get-Content $log | Write-Host }
        throw $message
    }
}
function UserPathHasApp { ([Environment]::GetEnvironmentVariable('Path', 'User') -split ';') -contains $app }

# Without other copies of FFmpeg in the PATH, so that the installer has to download it
$env:PATH = "$env:SystemRoot\System32;$env:SystemRoot"
$install = Start-Process $setup -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=`"$log`"" -Wait -PassThru
Assert ($install.ExitCode -eq 0) "The installer failed with code $($install.ExitCode)"

& "$app\alquife.exe" --version
Assert ($LASTEXITCODE -eq 0) 'alquife.exe does not run'
Assert (Test-Path "$app\ffmpeg.exe") 'ffmpeg.exe was not installed'
& "$app\ffmpeg.exe" -hide_banner -version | Select-Object -First 1
Assert ($LASTEXITCODE -eq 0) 'ffmpeg.exe does not run'
Assert ((Test-Path "$app\LICENSE") -and (Test-Path "$app\THIRD-PARTY-LICENSES.txt")) 'The licenses were not installed'
Assert (Test-Path "$app\LICENSE-FFmpeg.txt") 'The FFmpeg license was not installed'
Assert (UserPathHasApp) 'Alquife was not added to the PATH'
$shortcuts = Join-Path ([Environment]::GetFolderPath('Programs')) 'Alquife*.lnk'
Assert (@(Get-Item $shortcuts).Count -eq 2) 'The Start menu shortcuts are missing'

$uninstall = Start-Process "$app\unins000.exe" -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait -PassThru
Assert ($uninstall.ExitCode -eq 0) "The uninstaller failed with code $($uninstall.ExitCode)"
Assert (-not (Test-Path "$app\alquife.exe")) 'alquife.exe is still there after uninstalling'
Assert (-not (Test-Path "$app\ffmpeg.exe")) 'ffmpeg.exe is still there after uninstalling'
Assert (-not (UserPathHasApp)) 'Alquife is still in the PATH after uninstalling'
Assert (-not (Test-Path $shortcuts)) 'The shortcuts are still there after uninstalling'
Write-Host 'The installer works'
