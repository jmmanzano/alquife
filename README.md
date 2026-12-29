# Alquife

A Subsonic music client written in Rust and powered by FFmpeg, with a terminal interface and a graphical window. Works on Windows and Linux.

![Alquife in the terminal](screenshots/alquife.png)

Alquife is a fork of [Ferrosonic](https://github.com/jaidaken/ferrosonic) with FFmpeg audio playback, a graphical window, radio streaming, and native Windows support. See the [changelog](CHANGELOG.md) for what is new in each version.

## Features

- **FFmpeg audio playback** - High-quality audio streaming on Windows and Linux
- **Artist/album browser** - Tree-based navigation with artist and album listings
- **Graphical window** - Optional, compatible with classic Winamp skins (`alquife gui`)
- **Equalizer** - Ready-made presets, and your own
- **Playlists** - Browse and play server playlists with shuffle
- **Internet radio** - Play radio stations configured on your Subsonic server, or search for them in Radio Browser
- **Queue management** - Add, remove, reorder, shuffle, and skip low-rated songs
- **Offline song cache** - Automatically cache played songs or download selected songs and albums for offline playback
- **Album covers** - Display the currently playing album's artwork alongside the queue
- **Session persistence** - Restores queue and UI state between runs
- **25 built-in themes** - Dark and light themes (Monokai, Dracula, Nord, Catppuccin, etc.)
- **Custom themes** - Create your own themes as TOML files ([where to put them](#theme-not-applying))
- **Mouse support** - Clickable navigation and progress bar seeking
- **Desktop integration** - Song notifications, and MPRIS2 media controls on Linux
- **Audio device selection** - Switch between speakers and Bluetooth devices (F8)
- **Keyboard-driven** - Vim-style navigation (j/k) and arrow keys

## Installation

### Dependencies

Alquife requires **FFmpeg** at runtime.

Optional dependencies:
- **PipeWire** / **PulseAudio** - For audio device management (Linux)
- **D-Bus** - MPRIS2 desktop media controls (Linux)

### Quick Install (Linux)

Supports Arch, Fedora, and Debian/Ubuntu:

```bash
curl -sSf https://raw.githubusercontent.com/jmmanzano/alquife/main/install.sh | sh
```

### Windows

Download `alquife-windows-x86_64-setup.exe` from
[Releases](https://github.com/jmmanzano/alquife/releases) and run it. It installs
Alquife for your user, without administrator rights, downloads FFmpeg if you do
not have it, and adds the Start menu shortcuts. The installer is not signed, so
Windows SmartScreen may show a warning the first time.

Once the package has been accepted into the WinGet community repository, it can
also be installed with:

```powershell
winget install --id jmmanzano.Alquife --exact
winget install --id Gyan.FFmpeg --exact
```

WinGet installs the portable command-line executable, not the shortcuts or FFmpeg
added by the installer. Restart the terminal if the commands are not found.

There is also a zip for a manual installation:

1. Download `alquife-windows-x86_64.zip` from [Releases](https://github.com/jmmanzano/alquife/releases)
2. Extract the zip
3. Run `install.bat` (downloads and installs FFmpeg if needed)
4. Launch Alquife from Start Menu or Desktop. These shortcuts open the terminal interface; for the window, run `alquife gui`, or `alquife-gui.exe` to open it without a terminal

The [installation guide](packaging/windows/INSTALL_GUIDE.md) (in Spanish) has the details, including how to uninstall.

### Linux Releases

- **Binary**: `alquife-linux-x86_64`
- **Debian package**: `.deb` with desktop integration
- **APT repository**: on amd64 Debian/Ubuntu systems, install with:

```bash
curl -fsSL https://jmmanzano.github.io/alquife-apt/key.gpg | sudo tee /usr/share/keyrings/alquife-archive-keyring.gpg >/dev/null
echo "deb [arch=amd64 signed-by=/usr/share/keyrings/alquife-archive-keyring.gpg] https://jmmanzano.github.io/alquife-apt stable main" | sudo tee /etc/apt/sources.list.d/alquife.list
sudo apt update
sudo apt install alquife
```

Verify the key fingerprint against the maintainer's independently published
fingerprint before trusting it. Updates are installed with `sudo apt update &&
sudo apt upgrade`. Packages are built on Ubuntu 22.04; older systems or other
distributions may not satisfy their runtime library requirements.

When using a package manager, update through it. Alquife only shows a notice when a new version is available; turn it off in **F6 → Update notices**.

### Build from Source

```bash
git clone https://github.com/jmmanzano/alquife.git
cd alquife
cargo build --release
sudo cp target/release/alquife /usr/local/bin/
```

Requires the Rust toolchain. On Linux, also pkg-config and the development headers of OpenSSL, D-Bus and ALSA (`libssl-dev`, `libdbus-1-dev` and `libasound2-dev` on Debian/Ubuntu).

## Usage

```bash
alquife                    # Terminal interface
alquife -c config.toml     # Custom config file
alquife -v                 # Verbose logging
alquife gui                # Graphical window, compatible with classic Winamp skins
alquife gui --skin my.wsz  # Try a skin without installing it
alquife --licenses         # Licenses of Alquife and of the software it includes
alquife --version
```

Only one copy of Alquife can be open at a time, because the terminal and the window share the same queue.

## Graphical window

`alquife gui` opens a window with the player, the equalizer and the playlist, with the skin of Alquife or with the frame, buttons and colors of any classic Winamp skin.

- **Other skins**: press **Menu** and choose **Add skins** to open the skins folder (`~/.config/alquife/skins` on Linux). Copy any classic `.wsz` skin there and pick it in the same menu. Skins without images for the media library window keep their own colors and borrow the missing pieces from the skin of Alquife, or from the one of Winamp 2.91 if you add it with the name `base-2.91.wsz`. Modern `.wal` skins are not supported.
- **Classic Winamp panels**: this option of the menu shows the three original panels of Winamp 2 instead. It needs a classic skin, because the one of Alquife does not have them. To go back, open the menu in their top left corner.
- **Size**: drag the bottom right corner. The menu also makes everything bigger, from 1x to 4x. Some Wayland desktops, such as COSMIC, do not let programs change their own size: there the window closes and opens again with the new one.
- **System tray**: the minimize button sends the window there, and the music keeps playing. Click the icon to hide or show the window; opening Alquife again also shows it. Its menu also changes the song and quits. On desktops without a system tray, such as GNOME without extensions, the window is minimized.
- **Library, radios, server and sound output**: press **Library** or `L` to open or close it at the right of the player, in the same window. Drag the border between both to share out the width (with classic panels it is fixed). After a click in the library, the arrow keys and `Enter` are for its list.
- **Internet radio**: in the library, search stations by name, country or genre in [Radio Browser](https://www.radio-browser.info), play them, or add them to your server.
- **Equalizer**: moving a slider saves the result in a preset called `Custom`; your other presets are not modified. The sliders cover ±20 dB and Alquife's own bands: place the pointer over one to see its real frequency.

| Key | Action |
|---|---|
| `Z` / `X` / `C` / `V` / `B` | Previous / Play / Pause / Stop / Next |
| `↑/↓` | Volume |
| `←/→` | Seek ±5s |
| `Enter` / `Del` | Play / remove the selected songs |
| `Ctrl+A` | Select the whole playlist |
| `L` | Open or close the library |

To build Alquife without the window, use `cargo build --release --no-default-features`.

## Configuration

Config file: `~/.config/alquife/config.toml` on Linux, `%LOCALAPPDATA%\Alquife\config.toml` on Windows

```toml
BaseURL = "https://your-subsonic-server.com"
Username = "your-username"
Password = "your-password"
Theme = "Default"
NonStopMode = false
AudioOutputDevice = ""
ShowCoverArt = true
CacheSizeGB = 1
RadioBrowserEnabled = false
EqualizerEnabled = false
RepeatQueue = false
Notifications = false
AutoUpdateEnabled = true
```

`AutoUpdateEnabled` only turns on the notice of new versions: Alquife never updates itself. The window also saves its skin and size here, in the settings that start with `Gui`.

Configure the server connection directly in Alquife: page **F5** in the terminal, or **Library → Server** in the window.

### Album covers

The queue page (F2) displays the current song's album cover, fetched from the Subsonic server. Alquife detects supported terminal graphics protocols (Kitty, Sixel, or iTerm2) and falls back to Unicode color blocks when native graphics are unavailable. Image quality therefore depends on your terminal and its settings.

To disable artwork, open **F6 → Album covers** and use `←`, `→`, `Enter`, or `Space` to switch it off. The setting is saved automatically. You can also set `ShowCoverArt = false` in the configuration file. When disabled, Alquife does not request cover images and the queue uses the full page width.

### Offline playback and cache

Alquife starts when the server is unavailable and restores the saved queue. The footer displays **Connected** or **Offline**, based on periodic authenticated server checks. When offline, **F1 Artists** groups cached tracks by album: select an album to play its cached tracks, or a track to start there, and press Enter (or double-click). This replaces the queue only when playback is requested. Other songs require the server. In **F2 Queue**, press `O` to replace the queue with the available cached songs.

Songs played online are downloaded in the background when the cache is available. To download manually, press `D` on a selected song in F2, or on a selected song or album in F1. Downloads require a server connection. The cache has a shared size limit, and older entries may be removed to make room, including manually downloaded songs. Only completed downloads are available offline.

Set **F6 → Cache size** to an integer from 0 to 5 GB (default 1 GB). The setting is saved as `CacheSizeGB`; 0 disables caching and removes cached entries where possible. Cache data is separated by server and user, under `%LOCALAPPDATA%\Alquife\cache\songs` on Windows and `$XDG_CACHE_HOME/alquife/songs` (normally `~/.cache/alquife/songs`) on Linux. Cache content is disposable and is not a backup of your music.

To remove cached songs without changing the size limit, choose **F6 → Clear cache** and press Enter twice to confirm. This clears cached songs for all configured servers and users and stops playback if a cached file is playing.

## Keyboard Shortcuts

### Global

| Key | Action |
|---|---|
| `q` | Quit |
| `p` / `Space` | Play/Pause |
| `l` | Next track |
| `h` | Previous track |
| `Shift+Left/Right` | Seek ±10s |
| `t` | Cycle theme |
| `Ctrl+R` | Refresh the library from the server |
| `F1` | Artists |
| `F2` | Queue |
| `F3` | Playlists |
| `F4` | Radio |
| `F5` | Server settings |
| `F6` | Settings |
| `F7` | Equalizer |
| `F8` | Audio devices |

### Artists (F1)

| Key | Action |
|---|---|
| `↑/↓` or `k/j` | Navigate artists/albums |
| `←/→` | Collapse/expand, move panes |
| `e` | Add to queue |
| `n` | Add as next song |
| `0-5` | Rate song |
| `/` | Filter artists |
| `Enter` | Play selected |
| `D` | Download the selected song or album to the cache (online) |

When offline, F1 shows cached albums and tracks. Use `↑/↓` and `Enter`, or double-click, to play the selected album or track.

### Queue (F2)

The left pane contains the queue; the right pane shows the currently playing album's cover when artwork is enabled.

| Key | Action |
|---|---|
| `↑/↓` or `k/j` | Navigate |
| `d` | Remove song |
| `J/K` | Move song up/down |
| `r` | Shuffle queue |
| `c` / `C` | Clear history / Clear queue |
| `f` / `F` | Raise / lower the minimum rating to play (unrated songs always play) |
| `0-5` | Rate song |
| `Enter` | Play selected |
| `D` | Download the selected song to the cache |
| `O` | Replace the queue with cached songs |

### Playlists (F3)

| Key | Action |
|---|---|
| `↑/↓` or `k/j` | Navigate |
| `Tab` or `←/→` | Switch pane |
| `e` | Add the playlist or the selected song to the queue |
| `n` | Add the selected song as next |
| `r` | Play the playlist shuffled |
| `Enter` | Play |

### Radio (F4)

Radio Browser is an optional, independent source alongside the stations configured on your Subsonic/Navidrome server. Enable **F6 → Radio Browser** (off by default), then press `Tab` in F4 to switch sources. Radio Browser initially shows up to 100 popular working stations. Press `/` to open the search form: enter any combination of station name, country name and genre/tag, use `Tab` or `↑/↓` to change fields, and press `Enter` to search or `Esc` to cancel. Empty fields are ignored; clear all three to restore the popular list. Country and genre values depend on Radio Browser's data (for example `Spain` and `rock`). Press `r` to retry or refresh. Select a result and press `Enter` (or double-click) to play. Radio Browser requires internet access, but does not require a connection to your Subsonic server. Station availability depends on external streams. Add, edit and delete apply only to the server's stations.

To save a Radio Browser result to your Subsonic/Navidrome server, select it and press `a`. Its name, stream URL and homepage are sent to the server; switch sources with `Tab` to find it in the server's radio list. Saving requires a configured, reachable server and permission to create stations. Errors are shown in the footer.

The setting is persisted as `RadioBrowserEnabled` in the configuration file.

| Key | Action |
|---|---|
| `↑/↓` | Navigate stations |
| `Tab` | Switch radio source (when Radio Browser is enabled) |
| `/` | Search Radio Browser by name, country and/or genre |
| `a` | Add a new server station, or save the selected Radio Browser result to the server |
| `e` / `d` | Edit / delete the selected server station |
| `r` | Refresh |
| `Enter` | Play |
| `s` | Stop |

### Equalizer (F7)

| Key | Action |
|---|---|
| `↑/↓` or `←/→` | Choose preset |
| `Enter` / `Space` | Turn the equalizer on/off |
| `e` | Edit the bands of the preset |
| `n` | New preset, copied from the current one |
| `R` | Rename preset |
| `D` | Delete preset |

While editing, `↑/↓` choose the band, `←/→` change it by 0.5 dB (2 dB with `Shift`), `0` sets it to zero, `r` resets the preset and `Esc` saves.

### Audio Devices (F8)

| Key | Action |
|---|---|
| `↑/↓` | Change filter / Navigate devices |
| `Tab/→` | Switch pane |
| `Enter` | Select device |
| `Del` | Use system default |
| `r` | Refresh device list |

## Supported Servers

Alquife works with any Subsonic-compatible server:
- Subsonic
- Navidrome
- Airsonic
- Gonic
- Ampache

## License

Alquife is released under the [MIT License](LICENSE). It contains code from [Ferrosonic](https://github.com/jaidaken/ferrosonic), also under the MIT License.

The notices of the libraries and fonts included in the program are in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt), and `alquife --licenses` prints them. After changing the dependencies, update that file with `python3 packaging/third-party-licenses.py`.

FFmpeg is a separate program with its own license, and is not part of Alquife.

Alquife is not affiliated with or endorsed by Winamp or its owners. Winamp is a trademark of its respective owner, and is only mentioned to describe the format of the skins. Winamp skins are not included and belong to their authors; the skin of Alquife is original and part of the program.

## Contributing

Issues and pull requests welcome! Check out the [GitHub repository](https://github.com/jmmanzano/alquife).

## Troubleshooting

### No audio output
- Ensure FFmpeg is installed: `ffmpeg -version`
- Check that your Subsonic server URL is correct (F5)
- Try setting `RUST_LOG=debug` for detailed logs

### Audio device not appearing
- Linux: Ensure PipeWire/PulseAudio is running
- Windows: Check Sound settings → Advanced → App volume and device preferences
- Press `r` on the Audio Devices page (F8) to refresh

### Theme not applying
Place custom theme TOML files in:
- Linux: `~/.config/alquife/themes/`
- Windows: `%LOCALAPPDATA%\Alquife\themes\`

### Album cover looks pixelated

Your terminal may not support a native graphics protocol, causing Alquife to use Unicode color blocks. Try a terminal that supports Kitty graphics or Sixel, or reduce the terminal font size to give the fallback more cells to work with.
