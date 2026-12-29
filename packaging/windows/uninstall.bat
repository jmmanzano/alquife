@echo off
setlocal EnableExtensions DisableDelayedExpansion

echo Alquife Windows uninstaller
echo =============================
echo.

set "INSTALL_DIR=%LOCALAPPDATA%\Alquife"
set "SHORTCUT_NAME=Alquife.lnk"
set "START_MENU_DIR=%APPDATA%\Microsoft\Windows\Start Menu\Programs"
set "DESKTOP_DIR=%USERPROFILE%\Desktop"

REM Check if installation directory exists
if not exist "%INSTALL_DIR%" (
  echo Alquife is not installed at "%INSTALL_DIR%".
  echo Nothing to uninstall.
  exit /b 0
)

echo.
echo This will uninstall Alquife from "%INSTALL_DIR%"
echo.
set "CONFIRM="
set /p "CONFIRM=Are you sure you want to continue? (Y/N): "
if /i not "%CONFIRM%"=="Y" (
  echo Uninstall cancelled.
  exit /b 0
)

REM The settings are in the same folder as the program
echo.
echo Your settings, themes, skins, equalizer presets and downloaded songs are in the same folder.
set "REMOVE_CONFIG="
set /p "REMOVE_CONFIG=Do you want to remove them too? (Y/N): "

echo.
echo Removing the program...
if exist "%INSTALL_DIR%\alquife.exe" del /F /Q "%INSTALL_DIR%\alquife.exe"
if exist "%INSTALL_DIR%\alquife.exe" (
  echo Error: could not remove alquife.exe. Close Alquife and run this again.
  exit /b 1
)
for %%F in (alquife-gui.exe alquife.ico LICENSE THIRD-PARTY-LICENSES.txt) do (
  if exist "%INSTALL_DIR%\%%F" del /F /Q "%INSTALL_DIR%\%%F"
)
if exist "%INSTALL_DIR%\ffmpeg" rmdir /S /Q "%INSTALL_DIR%\ffmpeg"

echo.
echo Removing shortcuts...
if exist "%START_MENU_DIR%\%SHORTCUT_NAME%" (
  del /F /Q "%START_MENU_DIR%\%SHORTCUT_NAME%"
  echo Removed Start Menu shortcut.
)

if exist "%DESKTOP_DIR%\%SHORTCUT_NAME%" (
  del /F /Q "%DESKTOP_DIR%\%SHORTCUT_NAME%"
  echo Removed Desktop shortcut.
)

echo.
echo Removing from PATH...
call :RemoveFromPath "%INSTALL_DIR%"
call :RemoveFromPath "%INSTALL_DIR%\ffmpeg\bin"

echo.
if /i "%REMOVE_CONFIG%"=="Y" (
  rmdir /S /Q "%INSTALL_DIR%"
  echo Settings removed.
) else (
  echo Your settings were kept in "%INSTALL_DIR%".
)

echo.
echo Uninstallation complete.
exit /b 0

:RemoveFromPath
set "PATH_ENTRY=%~1"
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$target = [System.IO.Path]::GetFullPath($env:PATH_ENTRY);" ^
  "$current = [Environment]::GetEnvironmentVariable('Path', 'User');" ^
  "if ([string]::IsNullOrWhiteSpace($current)) { $parts = @() } else { $parts = $current -split ';' | Where-Object { $_ -and $_.Trim() -ne '' } }" ^
  "$newParts = @($parts | Where-Object { $_.TrimEnd('\\') -ine $target.TrimEnd('\\') });" ^
  "if ($newParts.Count -lt $parts.Count) { [Environment]::SetEnvironmentVariable('Path', ($newParts -join ';'), 'User'); Write-Host ('Removed from user PATH: ' + $target) } else { Write-Host ('Not found in user PATH: ' + $target) }"
exit /b 0
