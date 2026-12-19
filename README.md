# Auxora

Auxora displays synchronized, animated lyrics on **Windows 10/11 (x64)** and **Linux**. Start a song in Spotify or another supported player, then open Auxora. Choose a style from the top notch. Press **F** for fullscreen and **Space** to pause or resume.

## Install on Windows

1. Sign in to GitHub and open [Windows portable builds](https://github.com/VMadhav007/kyomei-verse/actions/workflows/windows.yml).
2. Open the latest successful **main** run with a green check. Under **Artifacts**, download **Auxora-Windows-x64**.
3. Right-click the ZIP, choose **Extract All**, then open **bin → auxora.exe**. Keep the extracted folders together. You can create a desktop shortcut to the executable.

The portable build includes GTK and the bundled font. It needs Windows 10 version 1809 or newer, or Windows 11. No Rust or MSYS2 installation is needed to run it. GitHub stores build artifacts for a limited time. If the download has expired, see [Build on Windows](#build-on-windows).

## Install on Linux

On Ubuntu 24.04 or newer, or Debian 13 or newer, open a terminal and run the following commands. Install [Rust 1.88 or newer](https://rustup.rs/) first if you do not already have Cargo.

```sh
sudo apt update
sudo apt install git build-essential libgtk-4-1 libjson-c5 fonts-noto-core curl ca-certificates
git clone https://github.com/VMadhav007/kyomei-verse.git
cd kyomei-verse
cargo build --release --locked
./target/release/auxora
```

For a desktop launcher on x86-64, run `sh packaging/build.sh` in the same folder, then install the generated package with `sudo apt install ./target/dist/kyomei-verse_*_amd64.deb`.

## First song

- **Live playback** follows the current Windows media session or an MPRIS player on Linux. The player determines which controls, timing information and artwork are available.
- **Waiting for playback** means Auxora has no active song. Start playback and check that the player appears in Windows media controls or supports MPRIS on Linux. Auxora retries automatically.
- **Missing lyrics** can be supplied with **Ctrl+O**. Open a timed `.lrc` file while the matching song is playing. For a standalone demo, run `./target/release/auxora --lrc src/afterglow.lrc` from a Linux checkout and press **Space**.
- **Privacy** — live mode sends the title, main artist and, when available, album and duration to [LRCLIB](https://lrclib.net/docs). Use `--offline` to disable online lyric and artwork requests. Local files, system-provided Windows thumbnails and playback controls remain available.

## Build on Windows

Install [MSYS2](https://www.msys2.org/), open **MSYS2 UCRT64** and run `pacman -Syu`. If prompted, close and reopen the same shell and repeat the update. Then run

```sh
pacman -S --needed git mingw-w64-ucrt-x86_64-{gcc,rust,gtk4,json-c}
git clone https://github.com/VMadhav007/kyomei-verse.git
cd kyomei-verse
bash packaging/windows.sh
```

Open the printed output folder, then double-click `bin/auxora.exe`. For the examples below, replace `./target/release/auxora` with `.\bin\auxora.exe` when running PowerShell from the extracted folder.

## Appearance

The player uses Geist for the title and controls, falling back to Inter or Noto Sans. The **Default** font setting uses bold Inter in Constellation and Gloock in Space. New York falls back to the system serif if unavailable.

```sh
./target/release/auxora --live --offline
./target/release/auxora --reduce-motion
```

## Album artwork

On Windows, live mode reads the media session thumbnail. On Linux, it uses the original artwork URL from MPRIS metadata. The current cover supplies the colors for the default album-color background. To use your own high-resolution cover, pass a local image:

```sh
./target/release/auxora --cover /path/to/cover.jpg
```

## Resource limits

One artwork worker downloads at a time. When tracks change quickly, only the newest pending artwork and lyric jobs are kept. The player queues up to eight control requests and reports when busy. The app normally samples playback every 500 ms, once a second when paused and every two seconds without a player. Controls trigger an immediate refresh and one follow-up sample after 100 ms for players that publish updates late. Timed animation updates are spaced at least 16 ms apart. Use `--reduce-motion` to minimize background animation.

Covers are limited to 15 MiB, 8192 pixels per side and 16,777,216 total pixels. The decoder requests a maximum long edge of 2048 pixels. Use PNG or JPEG. GIF is disabled. Invalid live artwork falls back to the default sleeve.

Local LRC files are limited to 512 KiB, 4096 timestamped rows and 1 MiB of lyric data after expanding repeated timestamps. Each row allows 8192 bytes including word timing and 4096 bytes of displayed text.

## Kinetic modes

Use the top tabs to switch directly between **Cover**, **Poster**, **Constellation**, **Space**, **Pop**, **Orbit** and **Aura**. The folder opens local lyrics. The sliders open background and font settings. The window controls are on the right. In Cover, click the artwork to enter Constellation. Click the thumbnail or the Cover tab to return. Poster hides the thumbnail and track details. Drag the timeline to preview a timestamp and release to seek.

In Cover, the default **Album color** background follows the artwork. Choose **Liquid glass** for moving patches of frost that reveal the album cover, with curved reflections and a traveling edge glow, **Full artwork** for a sharp cover background, or **Midnight** for a dark background. Launch with `--constellation` to open timed lyrics directly. Constellation defaults to **Aura glow**, with the same dark background, moving edges and palette as Aura. The notch and playback controls sit over the scene without moving the lyrics. In windowed mode both stay visible. In fullscreen each hides independently after five seconds of inactivity, even when paused. Move the pointer to the top edge to reveal the notch or to the bottom edge for playback controls. Keyboard focus, open menus and active drags keep the relevant controls available. Full artwork and Liquid glass fit the entire cover in fullscreen and soften the surrounding edges.

Constellation draws a sparkling line to each new word. A ring opens around its star and the previous word shrinks into a small label. Held notes use larger text. The field fades into a new one after 20 stars or a pause of at least 1.8 seconds. Lines and phrases without individual word timestamps are split evenly across their available time.

Aura moves the active word through a vertical stack, with smaller neighboring words above and below it. When a track only has line timestamps, the app estimates the word timing evenly within each line.

Choose **Aura** or launch with `--aura` for kinetic lyric animation. Short cues share a slot, alternating line endings get a peach highlight or a parenthesized echo, and individual letters bend and bounce into place. Aura uses Space’s near-black background and moving edge glow. A palette sampled from the album cover colors both the glow and the lyrics. Without a palette, Aura uses red and gold defaults. The default typeface is BBH Hegarty, included under the [SIL Open Font License](assets/BBHHegarty-OFL.txt). Keep the assets directory beside the executable if you move it outside the checkout.

Choose **Orbit** or launch with `--orbit` for violet nebulae, crossing neon ships and lyrics that pull back as the next words arrive. The wallpaper is generated locally and cached while Orbit is open. Animation runs at about 30 frames per second at normal speed, with extra updates at lyric cues. Pausing stops animation. Use `--reduce-motion` to keep the ships stationary and update the words only on their cues.

Choose **Pop** or launch with `--pop` for oversized words and growing phrases on cobalt blue. Two-word lines stack, and held endings on oversized lines appear in a bright pink inset. Pop uses Prompt Black when available and keeps its own solid background. Letters spread sideways at a steady height as the phrase fills the screen. Two-word lines start in the upper row. Short phrases slide up to reveal their final word below. Words under 100 ms skip the slide. Press **F** for fullscreen or use `--reduce-motion` to disable slides and fades.

Choose **Poster** or launch with `--poster` for slanted headlines, smaller lowercase connecting words in the same font family and outline reveals. Poster starts with **Liquid glass**. Cover, Poster and Constellation each remember their own background for the current session. Each line builds on its word timestamps, or at equal intervals if the file only has line timestamps. Words appear at full opacity on their first frame. Rapid passages skip the scale animation and simultaneous words appear together. Press **F** for fullscreen. With `--reduce-motion`, words appear without zoom and the background stays still.

Choose **Space** for a starfield with lyrics that fly toward the viewer. Colored light moves around the edges in time with playback. Press **F** for fullscreen, where the controls hide when idle. Move the pointer to the bottom edge to reveal them. Space follows word timestamps when available and spaces the words evenly across each line otherwise. During rapid passages, Space holds a short phrase in view and highlights each word on its beat. Slower words retain their full fly-through. Launch directly with `--space`. With `--reduce-motion`, Space displays the current word over a stationary starfield.

Dirty Stain and Prompt Black use fonts installed on your system. Install the TTF or OTF files through Windows Settings or in `~/.local/share/fonts/` on Linux, then restart Auxora. Missing fonts fall back to system sans.

## Local lyrics

**Ctrl+O** accepts UTF-8 lyric files. Standard LRC timestamps highlight lines. Enhanced LRC word timestamps add word-by-word highlighting. In Live mode a local file follows the current track’s clock until the track changes. Starting with `--lrc` opens the file paused on a standalone lyric clock. Add `--live` to sync the file to the current track.

```sh
./target/release/auxora --lrc /path/to/song.lrc
./target/release/auxora --live --lrc /path/to/song.lrc
```

| Shortcut | Action |
| --- | --- |
| Space | Play or pause |
| Tab or Shift+Tab | Move focus between controls |
| Enter | Activate the focused button |
| Left or Right | Seek five seconds |
| F11 or F | Toggle fullscreen |
| Escape | Exit fullscreen |
| Ctrl+O | Open an LRC file |
| M | Open or close the appearance menu |

## Resource use

Auxora uses GTK, Cairo and Pango. The Windows build also uses Microsoft’s Rust bindings for Windows APIs. It defaults to the Cairo renderer to reduce memory use and honors an existing `GSK_RENDERER` setting. It caches shaped text and artwork, and redraws the lyrics and progress independently. Playback position advances on a monotonic clock. Only the active style schedules animation. Style changes release the previous style’s textures, layouts and effects. Scaled lyrics reuse vector outlines, which keeps text sharp without storing a separate bitmap for each size.

At normal playback speed, Aura and Constellation transitions update about every 16 ms, the edge glow in Space, Aura and Constellation at 25 fps, Liquid glass at about 24 fps and other lyric animations at about 30 fps. Liquid glass caches the cover at window resolution and animates a separate translucent layer. Word cues can wake the renderer between frames. Aura, Pop, Poster and Constellation stop animating settled text. Pausing stops the lyrics and background motion. Use `--reduce-motion` for static backgrounds and cue-driven lyric updates.

Live mode requests lyrics on track changes. A missing lyric or unavailable service leaves playback controls usable.

```sh
cargo test --locked
./target/release/auxora --snapshot /tmp/auxora-preview.png
```
## Distribution and integration checks

Run `sh packaging/build.sh` on x86-64 Ubuntu with dpkg-deb installed. The installer and portable archive appear under `target/dist`. The archive requires the system libraries listed above. Extract it and launch `./kyomei-verse/auxora`.

The optional player fixture requires dbus-run-session, python3-dbus and python3-gi for tests only. Run `cargo test --offline --no-run`, then pass the emitted test executable to `dbus-run-session -- /usr/bin/python3 tests/mpris.py TEST_BINARY`. Test the public lyrics service separately with `cargo test --offline online_sample -- --ignored` (requires internet).
