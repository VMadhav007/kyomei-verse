# Auxora

Auxora is a native Rust lyric display for the Linux desktop. It uses PhoneDeck’s playback clock and lyric feed.

## Run

Install Rust 1.88 or newer and a C linker. On Debian or Ubuntu, install the native libraries and typeface with:

```sh
sudo apt install build-essential libgtk-4-1 libjson-c5 fonts-noto-core curl libglib2.0-bin
cargo build --release --offline
./target/release/auxora
```

The window opens in **Live** mode and follows Spotify or another MPRIS desktop player. Auxora reuses the PhoneDeck bridge on `127.0.0.1:8765` if it is already running. Otherwise it starts the bridge from the neighboring `phonedeck` checkout and leaves it available for other clients. Set `AUXORA_PHONEDECK` to the absolute path to `phonedeck.py` if your checkout is elsewhere. Open Spotify and play a track to see its lyrics.

The interface uses Inter when available, with Noto Sans as a fallback. The **Default** font setting uses New York in Constellation and Gloock in Space. New York falls back to the system serif if unavailable.

```sh
./target/release/auxora --live --port 8766
./target/release/auxora --reduce-motion
```

## Album artwork

Live mode uses the original artwork URL provided by the playback feed or the desktop player's MPRIS metadata. The current cover supplies the colors for the default album-color background. To use your own high-resolution cover, pass a local image:

```sh
./target/release/auxora --cover /path/to/cover.jpg
```

## Kinetic modes

Use the top tabs to switch directly between **Cover**, **Poster**, **Constellation**, **Space**, **Pop**, **Orbit** and **Aura**. The folder opens local lyrics. The sliders open background and font settings. The window controls are on the right. In Cover, click the artwork to enter Constellation. Click the thumbnail to return. Drag the timeline to preview a timestamp and release to seek.

In Cover, the default **Album color** background follows the artwork. Choose **Liquid glass** for moving patches of frost that reveal the album cover, with curved reflections and a traveling edge glow, **Full artwork** for a sharp cover background, or **Midnight** for a dark background. Launch with `--constellation` to open timed lyrics directly. Constellation defaults to **Aura glow**, with the same dark background, moving edges and palette as Aura. In fullscreen, Constellation hides the controls when idle. Move the pointer to the bottom edge to bring them back. Full artwork and Liquid glass fit the entire cover in fullscreen and soften the surrounding edges.

Choose **Aura** or launch with `--aura` for PhoneDeck’s mobile lyric animation. Short cues share a slot, alternating line endings get a peach highlight or a parenthesized echo, and individual letters bend and bounce into place. Aura uses Space’s near-black background and moving edge glow. PhoneDeck’s artwork palette colors both the glow and the lyrics. Without a palette, Aura uses the phone’s red and gold defaults. The default typeface is BBH Hegarty, included under the [SIL Open Font License](assets/BBHHegarty-OFL.txt). Keep the assets directory beside the executable if you move it outside the checkout.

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

At normal playback speed, Aura transitions update about every 16 ms, the edge glow in Space, Aura and Constellation at 25 fps, Liquid glass at about 24 fps and other lyric animations at about 30 fps. Liquid glass caches the cover at window resolution and animates a separate translucent layer. Word cues can wake the renderer between frames. Aura, Pop, Poster and Constellation stop animating settled text. Pausing stops the lyrics and background motion. Use `--reduce-motion` for static backgrounds and cue-driven lyric updates.

Live mode uses PhoneDeck’s long-poll feed and fetches lyrics when the track changes.

```sh
cargo test --offline
./target/release/auxora --snapshot /tmp/auxora-preview.png
```
# kyomei-verse
