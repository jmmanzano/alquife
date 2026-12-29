# Changelog

## 1.0.2

### Changed

- The library is attached to the right of the player, in the same window, instead of having its own.
- Clicking the icon of the system tray also hides the window, not only shows it.

## 1.0.1

### Added

- Icon in the system tray for the graphical window, with a menu to show it, change the song and quit.
- Opening Alquife again shows the window that is already open.

### Changed

- Minimizing the graphical window sends it to the system tray.

### Fixed

- On Windows, the graphical window no longer opens a terminal next to it.

## 1.0.0

### Added

- Graphical window (`alquife gui`) with the player, the equalizer, the playlist and the library. It has its own skin and accepts classic Winamp skins (`.wsz`).
- Internet radio search and playback in the window, like in the terminal.
- Windows installer, which also downloads FFmpeg if it is needed.
- `alquife --licenses`, and the license notices of Ferrosonic and of the libraries.

### Changed

- New icon.
- Alquife no longer installs its own updates: it only shows a notice when there is a new version.
- Only one copy of Alquife can be open at a time.
- The Linux binary is now published as `alquife-linux-x86_64`.
- Library requests run in the background, so the interface keeps responding.

### Fixed

- The sound goes to the chosen output device, and changing it keeps the position, the pause and the equalizer.
- Songs play to the end, and playback stops at the end of the queue.
- Radio stations reconnect after a cut, and songs that are not cached are skipped while offline.
- Servers with a path in their address work.
- The password is no longer written in logs or messages. On Linux, only its owner can read the configuration file.
- An invalid configuration file is backed up instead of being lost.
- `uninstall.bat` on Windows keeps the settings unless you ask to remove them.
- The PipeWire sample rate is restored when Alquife is closed or after a crash.
