# STR Launcher

Install, check and launch Skyrim Together Reborn (STR) on Windows or Linux.
The launcher installs directly into your game folder. Disable other STR
deployments in Vortex or Mod Organizer 2 before using it.

![STR Launcher](assets/screenshot.png)

## Which files do I need?

Use the exact SkyrimSE.exe build shown in **Info**. The
[STR 1.8.4 download page](https://www.nexusmods.com/skyrimspecialedition/mods/69993?tab=files)
lists newer builds than the [setup guide](https://wiki.tiltedphoques.com/tilted-online/guides/getting-started).
The launcher follows the file listing for client selection.

| Skyrim Special Edition | STR ZIP | Platform |
| --- | --- | --- |
| 1.7.104 | Main Files | Steam on Windows or Linux |
| 1.6.1170 | Optional Files → Skyrim Together Reborn for 1.6.1170 | Steam on Windows or Linux |
| 1.6.1179 | Same optional file for 1.6.1170 | GOG on Windows |

Pick **one** client ZIP and [Address Library All in One](https://www.nexusmods.com/skyrimspecialedition/mods/32444?tab=files).
The launcher checks the database for your exact runtime inside the archive.
[SKSE itself is optional](https://wiki.tiltedphoques.com/tilted-online/guides/client-setup/using-modorganizer2-mo2/utilities/address-library-for-skse).
The Anniversary Upgrade DLC is unnecessary. Disable it for the recommended
setup. Epic, Game Pass, VR, classic Skyrim and downgraded 1.5 builds are
unsupported, even if a game folder is detected. Linux client support is a
community Proton setup. The setup guide recommends Steam.

## Quick start

1. Start an unmodified game once through Steam (or GOG on Windows). Reach
   the main menu and quit. This creates SkyrimPrefs.ini and, on Linux, the
   game's Proton prefix. See [first launch](https://wiki.tiltedphoques.com/tilted-online/guides/client-setup/initial-setup/launching-the-game).
2. Get [STR Launcher](https://github.com/CyrixJD115/Skyrim-Together-Reborn-Launcher/releases).
   Confirm the detected folder in **Settings**. Select the folder containing
   SkyrimSE.exe if necessary.
3. Under **Settings → Offline mode**, select both original ZIPs. For automatic
   downloads, use your [Nexus personal API key](https://www.nexusmods.com/settings/api-keys)
   if your account allows direct downloads. The key is saved locally in
   config.json. Avoid sharing this file. An offline selection takes priority
   over a Nexus download. Linux may still need to download GE-Proton.
4. Press **Install Skyrim Together** or **Reinstall**. Expand **Launch readiness**
   to review outstanding issues. If prompted, close any running games before
   confirming the Steam restart. Use **Refresh checks** after making changes.
5. Select **Launch Together**. Start a fresh character and finish Helgen
   before connecting. Press **F2** or **Right Ctrl**, then Connect. Use the
   same STR release as the host and other players. Read the
   [play guide](https://wiki.tiltedphoques.com/tilted-online/general-information/playguide)
   before starting quests together.

**Upgrading from an older launcher?** Reinstall once using the complete ZIP.
Some earlier versions copied only the client folder, leaving both ESP files,
scripts, meshes and behaviors out of Data. Reinstall repairs those files and
enables the two official plugins after _ResourcePack.esl. Extra active plugins
are reported and left for you to review. If Skyrim.ccc already lists the
installed _ResourcePack.esl, the readiness check accepts its absence from
Plugins.txt. Skyrim can [load it automatically](https://github.com/Ortham/libloadorder/issues/43).

## Mouse and keyboard recovery

If Skyrim shows controller prompts or ignores the keyboard and mouse when a
controller or virtual gamepad is present, quit Skyrim and choose **Client →
Keyboard + Mouse**. Restart the game. This switches `[MAIN] bGamepadEnable`
to `0` in the existing SkyrimPrefs.ini, a [community workaround](https://steamcommunity.com/app/489830/discussions/0/4339861336971236343/).
It disables Skyrim gamepad input, including the built-in Steam Deck controller.
**Controller** re-enables it. **Restore input** restores the initial setting
from `SkyrimPrefs.ini.str-launcher-backup` alongside the preferences file.
This is an explicit preference shared with the base game and independent of
install and uninstall. The launcher leaves Steam Input mappings alone.

- **Windows** uses the system Documents folder, including redirects, under
  `My Games/Skyrim Special Edition`. GOG uses `Skyrim Special Edition GOG`.
- **Linux** uses the selected library's `steamapps/compatdata/489830/pfx/drive_c/users/steamuser/Documents/My Games/Skyrim Special Edition`
  with a My Documents fallback. Check the controller layout for the Steam entry
  you actually started. On Deck, bind a button to F2 for the multiplayer menu.
- **Lost control during a quest?** Close the overlay with F2 or Right Ctrl.
  In [STR 1.8.4](https://www.nexusmods.com/skyrimspecialedition/mods/69993),
  try **F3 → Restore player controls**. F2 can reveal the cursor in the debug
  menu. Some versions of Proton intercept F3. See the
  [SteamDeckSTR guide](https://github.com/Cyphs/SteamDeckSTR) for Linux notes.

### When a submenu scrolls by itself

1. Close Skyrim. In **Client → Test Menu Input**, leave the pointer over the
   launcher and take your hands off the controls for five seconds. This counts
   navigation presses (arrows, WASD positions and Page Up/Down), key repeats and
   vertical scroll events in the launcher. A single wheel motion can send several
   events. Switching windows cancels the test. Results stay in memory.
2. If numbers rise, try a different mouse, check for a held key and quit input
   remappers one at a time. On Windows, **Test Controllers** opens
   [Game Controllers](https://support.logi.com/hc/en-au/articles/360023179034-Access-the-Windows-Game-Controllers-test-page).
   Select a device and open **Properties → Test**. Look for movement at rest.
3. A quiet launcher test can miss game-specific inputs. Compare the same
   submenu using **Launch Skyrim** and **Launch Together** before connecting.
   Both use the installed game files. On Windows, close STR Launcher and run
   SkyrimTogether.exe directly with Steam open to isolate the launcher.
   If the issue persists in both games, disconnect gamepads, try **Keyboard +
   Mouse**, and check custom Steam Input layouts. **Restore Input** undoes the
   launcher preference change.

## Linux and Steam Deck

GE-Proton10-34 is the default. Wine 11 builds can close STR 1.8 at startup.
Check both **Proton tool** and **Steam compatibility**. Clear stale custom
launch options. Flatpak Steam needs access to your chosen library.

- **Replace the Skyrim launcher** keeps the original as _SkyrimSELauncher.exe
  and links SkyrimSELauncher.exe to STR. Steam starts multiplayer. The
  launcher's **Launch Skyrim** button bypasses this link with Proton.
- **Add a separate Steam game** keeps the original launcher and registers
  a multiplayer script using Skyrim's 489830 prefix. Both modes share Data
  and settings. Launching Skyrim directly does not remove deployed files.

### Fullscreen under Proton

Close Skyrim and select **Launch Together** in 0.2.1 or newer to fix a windowed
launch. If you usually start from Steam or a desktop shortcut, select
**Client → Proton display → Fullscreen** once before using the shortcut.
No reinstall is needed for this fix.

Install and Launch Together apply fullscreen by default in the selected
library's 489830 prefix. The launcher sets `bFull Screen=1` and
`bBorderless=0` in the `[Display]` section of SkyrimPrefs.ini. It keeps
your resolution, graphics and input settings. The base game shares this file.

- **Borderless** switches to a borderless window at the configured resolution.
- **Keep Current** stops automatic display changes for this prefix.
- **Restore Display** restores only the two flags from the first backup,
  `SkyrimPrefs.ini.str-launcher-display-backup`, and turns automatic changes off.

Steam and desktop shortcuts read the saved settings directly. If Skyrim
resets them, use **Launch Together** again. Check for conflicting windowed
launch options or display mods if the game still opens in a window.

## Host a server

Use **Server → Use Offline ZIP** to select the same STR ZIP, then **Install
Server**. It includes SkyrimTogetherServer.exe. Check the port and password
and press **Launch Server**. A local player connects to `127.0.0.1:10578`
with the default port. Friends on the same network can copy the LAN address.
The firewall notes show commands for the configured UDP port and never run
them. Stop the server before changing settings or updating. Server updates
keep STServer.ini and retain the preceding server folder in `server-previous`.
See [server configuration](https://wiki.tiltedphoques.com/tilted-online/guides/server-guide/server-configuration).

## Diagnostics and recovery

- **Install** checks archive layout, runtime and Address Library before
  replacing the client. It saves a file list in `.str-launcher-manifest.json`
  and keeps displaced files under `.str-launcher-originals`. **Uninstall**
  removes managed files and restores those originals and backed-up bundled
  Creation Club files. Keep a separate backup of modded game profiles and saves.
- **File integrity** compares known files with `version-manifest.json`.
  Large archives get a size check in the UI and a full hash on install.
  The current STR executable fingerprint covers the 1.7.104 main file.
  The optional 1.6 client is checked for compatibility and file layout.
- **Launch readiness** lists the active profile, missing files and required
  actions. Diagnostic reports include local paths. Review them before
  sharing. The rotating `launcher.log` is in the launcher config folder.
- If Steam file verification restores Creation Club files or the original
  launcher, run **Reinstall**. Check **Settings → Check updates** for
  matching STR and Address Library downloads.

## Command line

```bash
str-launcher --version
str-launcher --headless check --game-dir "/path/to/Skyrim Special Edition"
str-launcher --headless check --json
str-launcher --headless install --offline-str str.zip --offline-al addresslibrary.zip
str-launcher --headless input --mode keyboard
str-launcher --headless input --mode controller
str-launcher --headless input --mode restore
# Linux only
str-launcher --headless display --mode fullscreen
str-launcher --headless display --mode borderless
str-launcher --headless display --mode keep
str-launcher --headless display --mode restore
# Both platforms
str-launcher --headless launch
str-launcher --headless server --offline-server str.zip
str-launcher --headless --help
```

Run with Steam closed to apply Steam integration in one headless install.
Exit codes are 0 for success, 1 for a failed check or operation, and 2 for bad
usage. On Windows, use a terminal and redirect output for a saved report.

## Building from source

Use stable Rust, Python 3 and a full Git checkout. Linux also needs Wayland
and X11 development packages, curl and FUSE for AppImage packaging. Windows
CI uses MSVC. Run the same packaging command as CI from the repository root.

```bash
# Linux
python3 scripts/build.py
# Windows
python scripts/build.py
# Windows from Linux with the GNU Rust target and MinGW installed
python3 scripts/build.py --target x86_64-pc-windows-gnu
```

The packaged files go to `dist/`. For example, a clean build of commit 40
produces `STR-Launcher-v0.1.2-c40-1d4d867-Windows.exe` or
`STR-Launcher-v0.1.2-c40-1d4d867-Linux.AppImage`. Each ZIP contains the
matching executable. Linux also gets a standalone binary.

- `v0.1.2` comes from Cargo.toml. `c40` counts all commits reachable from
  HEAD. `1d4d867` is the first seven characters of the Git commit hash.
- A suffix like `-d8ab125` distinguishes uncommitted edits, including new
  untracked files. Check **Info** or run the executable with `--version`
  to identify a renamed build.
- The [release workflow](.github/workflows/release.yml) requires a clean
  checkout at a matching `v<version>` tag. It verifies that both ZIPs share
  a build ID before uploading to GitHub and Nexus.

`scripts/make-appimage.sh [output-dir]` uses the same packaging process.
Plain `cargo build --locked --release` leaves the usual development binary
in Cargo's target directory with a `-local` label.

Run the [CI checks](.github/workflows/ci.yml) locally with these commands.

```bash
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
python3 -B scripts/test_build.py
```

## Credits

- [Tilted Phoques](https://github.com/tiltedphoques) — Skyrim Together Reborn,
  and the dragon emblem used in this launcher's icon and menu
  ([TiltedEvolution skyrim_ui assets](https://github.com/tiltedphoques/TiltedEvolution))
- [Cinzel](https://fonts.google.com/specimen/Cinzel) (SIL Open Font License) —
  the carved-caps Skyrim-style heading font bundled with the launcher
- [Cyphs](https://github.com/Cyphs/SteamDeckSTR) (based on
  [pikdum](https://github.com/pikdum/steam-deck)'s scripts) — the Linux approach
  (launcher replacement, protonfixes localfix, config.vdf handling) is ported
  from and inspired by their MIT-licensed work
- [GloriousEggroll](https://github.com/GloriousEggroll/proton-ge-custom) — GE-Proton

## License

MIT — see [LICENSE](LICENSE).
