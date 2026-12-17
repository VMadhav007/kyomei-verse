# Auxora

Auxora is a native Rust lyric display for the Linux desktop. It reads playback directly from MPRIS desktop players over the session bus. No companion app, local server, Python process or listening port is required.

## Run

Install Rust 1.88 or newer and a C linker. On Debian or Ubuntu, install the native libraries and typeface with:

```sh
sudo apt install build-essential libgtk-4-1 libjson-c5 fonts-noto-core curl ca-certificates
cargo build --release --offline
./target/release/auxora
```

The window opens in **Live** mode and follows Spotify or another MPRIS desktop player. Playback controls go directly to that player. If no player is available, Auxora waits and retries automatically.

Live mode sends the song title, main artist and, when available, album and duration to [LRCLIB](https://lrclib.net/docs) for synchronized lyrics. It retrieves the player’s artwork from a local file or HTTPS URL. Use `--offline` to disable both online lookups and remote artwork while keeping desktop controls and local files. Launching with just `--lrc FILE` uses the standalone clock without connecting to a player.

The interface uses Inter when available, with Noto Sans as a fallback. The **Default** font setting uses bold Inter in Constellation and Gloock in Space. New York falls back to the system serif if unavailable.

```sh
./target/release/auxora --live --offline
./target/release/auxora --reduce-motion
```

## Album artwork

Live mode uses the original artwork URL provided by the desktop player’s MPRIS metadata. The current cover supplies the colors for the default album-color background. To use your own high-resolution cover, pass a local image:

```sh
./target/release/auxora --cover /path/to/cover.jpg
```

## Resource limits

One artwork worker downloads at a time. When tracks change quickly, only the newest pending artwork and lyric jobs are kept. The player queues up to eight control requests and reports when busy. The app normally samples playback every 500 ms, once a second when paused and every two seconds without a player. Controls trigger an immediate refresh. Timed animation updates are spaced at least 16 ms apart. Use `--reduce-motion` to minimize background animation.

Covers are limited to 15 MiB, 8192 pixels per side and 16,777,216 total pixels. The decoder requests a maximum long edge of 2048 pixels. Use PNG or JPEG. GIF is disabled. Invalid live artwork falls back to the default sleeve.

Local LRC files are limited to 512 KiB, 4096 timestamped rows and 1 MiB of lyric data after expanding repeated timestamps. Each row allows 8192 bytes including word timing and 4096 bytes of displayed text.

## Kinetic modes

Use the top tabs to switch directly between **Cover**, **Poster**, **Constellation**, **Space**, **Pop**, **Orbit** and **Aura**. The folder opens local lyrics. The sliders open background and font settings. The window controls are on the right. In Cover, click the artwork to enter Constellation. Click the thumbnail to return. Drag the timeline to preview a timestamp and release to seek.

In Cover, the default **Album color** background follows the artwork. Choose **Liquid glass** for moving patches of frost that reveal the album cover, with curved reflections and a traveling edge glow, **Full artwork** for a sharp cover background, or **Midnight** for a dark background. Launch with `--constellation` to open timed lyrics directly. Constellation defaults to **Aura glow**, with the same dark background, moving edges and palette as Aura. Playback controls stay visible in every windowed mode and when paused. During fullscreen playback, move the pointer into the bottom 83 pixels to reveal them. Full artwork and Liquid glass fit the entire cover in fullscreen and soften the surrounding edges.

Constellation draws a sparkling line to each new word. A ring opens around its star and the previous word shrinks into a small label. Held notes use larger text. The field fades into a new one after 20 stars or a pause of at least 1.8 seconds. Lines and phrases without individual word timestamps are split evenly across their available time.

Aura moves the active word through a vertical stack, with smaller neighboring words above and below it. When a track only has line timestamps, the app estimates the word timing evenly within each line.

Choose **Aura** or launch with `--aura` for kinetic lyric animation. Short cues share a slot, alternating line endings get a peach highlight or a parenthesized echo, and individual letters bend and bounce into place. Aura uses Space’s near-black background and moving edge glow. A palette sampled from the album cover colors both the glow and the lyrics. Without a palette, Aura uses red and gold defaults. The default typeface is BBH Hegarty, included under the [SIL Open Font License](assets/BBHHegarty-OFL.txt). Keep the assets directory beside the executable if you move it outside the checkout.

Choose **Orbit** or launch with `--orbit` for violet nebulae, crossing neon ships and lyrics that pull back as the next words arrive. The wallpaper is generated locally and cached while Orbit is open. Animation runs at about 30 frames per second at normal speed, with extra updates at lyric cues. Pausing stops animation. Use `--reduce-motion` to keep the ships stationary and update the words only on their cues.

Choose **Pop** or launch with `--pop` for oversized words and growing phrases on cobalt blue. Two-word lines stack, and held endings on oversized lines appear in a bright pink inset. Pop uses Prompt Black when available and keeps its own solid background. Letters spread sideways at a steady height as the phrase fills the screen. Two-word lines start in the upper row. Short phrases slide up to reveal their final word below. Words under 100 ms skip the slide. Press **F** for fullscreen or use `--reduce-motion` to disable slides and fades.

Choose **Poster** or launch with `--poster` for slanted headlines, small italic connecting words, pink accents and outline reveals. Poster starts with **Liquid glass**. Cover, Poster and Constellation each remember their own background for the current session. Each line builds on its word timestamps, or at equal intervals if the file only has line timestamps. Words appear at full opacity on their first frame. Rapid passages skip the scale animation and simultaneous words appear together. Press **F** for fullscreen. With `--reduce-motion`, words appear without zoom and the background stays still.

Choose **Space** for a starfield with lyrics that fly toward the viewer. Colored light moves around the edges in time with playback. Press **F** for fullscreen, where the controls hide when idle. Move the pointer to the bottom edge to reveal them. Space follows word timestamps when available and spaces the words evenly across each line otherwise. During rapid passages, Space holds a short phrase in view and highlights each word on its beat. Slower words retain their full fly-through. Launch directly with `--space`. With `--reduce-motion`, Space displays the current word over a stationary starfield.

Dirty Stain and Prompt Black use fonts installed on your system. Install the corresponding TTF or OTF files in `~/.local/share/fonts/` and restart Auxora. Missing fonts fall back to system sans.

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

Auxora uses system GTK, Cairo and Pango and builds without third-party Cargo dependencies. It defaults to the Cairo renderer to reduce memory use and honors an existing `GSK_RENDERER` setting. It caches shaped text and artwork, and redraws the lyrics and progress independently. Playback position advances on a monotonic clock. Only the active style schedules animation. Style changes release the previous style’s textures, layouts and effects. Scaled lyrics reuse vector outlines, which keeps text sharp without storing a separate bitmap for each size.

At normal playback speed, Aura and Constellation transitions update about every 16 ms, the edge glow in Space, Aura and Constellation at 25 fps, Liquid glass at about 24 fps and other lyric animations at about 30 fps. Liquid glass caches the cover at window resolution and animates a separate translucent layer. Word cues can wake the renderer between frames. Aura, Pop, Poster and Constellation stop animating settled text. Pausing stops the lyrics and background motion. Use `--reduce-motion` for static backgrounds and cue-driven lyric updates.

Live mode requests lyrics on track changes. A missing lyric or unavailable service leaves playback controls usable.

```sh
cargo test --offline
./target/release/auxora --snapshot /tmp/auxora-preview.png
```
## Distribution and integration checks

Run `sh packaging/build.sh` on x86-64 Ubuntu with dpkg-deb installed. The installer and portable archive appear under `target/dist`. The archive requires the system libraries listed above. Extract it and launch `./kyomei-verse/auxora`.

The optional player fixture requires dbus-run-session, python3-dbus and python3-gi for tests only. Run `cargo test --offline --no-run`, then pass the emitted test executable to `dbus-run-session -- /usr/bin/python3 tests/mpris.py TEST_BINARY`. Test the public lyrics service separately with `cargo test --offline online_sample -- --ignored` (requires internet).
