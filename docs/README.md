# taiko.rs

A small, fast osu!taiko client in Rust, built for Linux/Wayland, with Windows and Android builds.

- **Native Wayland** via winit (falls back to X11 automatically), **Vulkan** via wgpu.
- **Smooth scrolling**: the game clock free-runs on the monotonic clock and is gently
  steered toward the audio device position, so notes never step or jitter even though audio
  arrives in buffer-sized chunks. Every note position is computed from that clock each frame
  (no accumulated motion), drawn as analytically anti-aliased SDF shapes in a single
  instanced draw call — sub-pixel accurate at any resolution and refresh rate.
- **Low latency**: native **PipeWire** output with a 256-frame buffer, hitsounds mixed directly
  in the audio callback, and a dedicated render thread so key presses are handled and
  timestamped the instant they arrive — even while a vsync'd frame is waiting on the display.
- Plays native taiko maps and osu!standard converts (lazer's conversion rules: split
  sliders, drumrolls, swells, big notes), with lazer hit windows.

## Linux

Install or update with one command (no root needed):

```sh
curl -fsSL https://raw.githubusercontent.com/taiko-rs/taiko-rs/worktree-taiko-client/install.sh | sh
```

It downloads the latest x86_64 build from the [releases](https://github.com/taiko-rs/taiko-rs/releases/tag/latest)
to `~/.local/bin/taiko-rs`, adds it to the app menu (with an icon) and launches it. Run it again to
update; `sh -s -- --no-launch` installs without starting it and `sh -s -- --uninstall` removes it
(settings and maps are kept). The build needs glibc 2.39+ (Ubuntu 24.04+, Debian 13+, Fedora
40+, Arch...; older systems can build from source) and uses the system's PipeWire and ALSA libraries; the installer names the package to
install if one is missing. Maps come from your osu! Songs folder (osu-winello / Wine installs are
found on their own); without osu!, drop `.osz` files into `~/.local/share/taiko-rs/Songs`. taiko.rs's
own map files (`.rsz`, sets with `.tko` effects) open in the game with a double click.

## Build & run

```sh
cargo build --release
./target/release/taiko-rs                       # scans your osu! stable Songs folder (osu-winello / Wine)
./target/release/taiko-rs ~/Downloads/*.osz     # or any Songs folder, map folder, .osz, or .osu
./target/release/taiko-rs ~/Downloads/map.rsz   # imports a taiko.rs map file into the Songs folder
./target/release/taiko-rs map.osu               # a single .osu starts immediately
./target/release/taiko-rs --auto map.osu        # autoplay
./target/release/taiko-rs --info map.osu        # print converted map stats (headless)
```

Build needs `clang` and PipeWire headers for the default `pipewire` feature; build with
`--no-default-features` to use ALSA only, or set `TAIKO_ALSA=1` at runtime.

## Windows

Install or update with one PowerShell command (no admin needed):

```powershell
irm https://raw.githubusercontent.com/taiko-rs/taiko-rs/worktree-taiko-client/install.ps1 | iex
```

It downloads the latest build from the [releases](https://github.com/taiko-rs/taiko-rs/releases/tag/latest)
into `%LOCALAPPDATA%\Programs\taiko-rs`, adds Start menu and desktop shortcuts and launches it.
Maps come from your osu! stable Songs folder (`%LOCALAPPDATA%\osu!\Songs`); without osu!, drop
`.osz` files into `%APPDATA%\taiko-rs\Songs`. Settings live in `%APPDATA%\taiko-rs\config.txt`.
Both builds are produced by GitHub Actions on every push.

## Android

Install `taiko-rs-android.apk` from the [releases](https://github.com/taiko-rs/taiko-rs/releases/tag/latest)
(Android 8.0+, 64-bit ARM; allow installing from your browser or file manager when asked). To
update, install the new APK over the old one.

- **Maps**: open an `.osz`, an osu!lazer `.olz` or a `.rsz` with taiko.rs (from a file manager, your browser's downloads, Telegram...)
  or share it to taiko.rs, and it is imported; or get maps in **DOWNLOAD**. They live in
  `Android/data/io.github.lynerrr.taiko/files/taiko-rs/Songs` (reachable over USB), with the
  settings, scores and skins next to them. Uninstalling the app deletes that folder.
- **Touch**: during a song the screen is four columns, each a drum key, marked along the bottom.
  Settings → Input → *Touch layout* picks their order for your playstyle: **KDDK** (rim, centre,
  centre, rim), **KKDD**, **DKKD** or **DDKK** (K = rim / kat, D = centre / don). Two columns of the
  same colour always count as different hands, so hitting both is a big note. Everywhere else a
  finger works as the mouse (tap to click, drag the song list). **Back** pauses, closes menus and
  goes back, like Esc. A keyboard or gamepad with keys works as on desktop.
- Audio uses AAudio's low-latency path; set the offset with Settings → Offset → *Offset calibration*.
- Settings → Video → *Half resolution* (on by default on Android, off on desktop): the game is drawn
  at half the screen's resolution and scaled up exactly 2x, so every pixel is a crisp 2x2 block and
  the GPU does a quarter of the work.
- Not on Android: the self-updater (install new APKs instead), video export (needs ffmpeg) and
  Discord status.

Build it yourself with the Android SDK and NDK, a JDK, `cargo install cargo-ndk` and
`rustup target add aarch64-linux-android`:

```sh
android/build-apk.sh             # -> target/android/taiko-rs.apk
android/build-apk.sh --install   # and adb install it on the connected device
```

Releases are signed with the key in the `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASS` and
`ANDROID_KEY_ALIAS` repository secrets. With that key at `~/.android/taiko-rs-release.jks` (its
password in `taiko-rs-release.pass` next to it), local builds are signed with it too, so either
installs over the other; otherwise they use the SDK debug key, and switching between the two means
uninstalling first (which deletes the app's songs). Keep a backup of the key: a new one can't update
installed copies.

The game is this crate's library started from `android_main` in a NativeActivity, with one small
Java class (`android/java`) for importing opened files; no Gradle. Logs go to logcat (`adb logcat
-s taiko-rs`).

### Updates

Installed builds update themselves: at startup taiko.rs asks GitHub whether the `latest` release
was built from a newer commit than it was, and if so a green **update** badge appears top right in
the menus. Click it or press **Ctrl+U** (or Settings → Updates → *Update*) and it downloads the
new build, swaps it in (on Windows the running exe is moved aside to `taiko-rs.exe.old`, deleted on
the next start) and restarts into it. *Check at startup* turns the check off. Builds made with
`cargo build` don't know their commit and never update themselves.

**Dev builds.** Pushes to the `dev` branch publish test builds as the `dev-build` pre-release
(not `dev`, so the tag isn't mistaken for the branch). Settings →
Updates → **Build channel** switches to them (or back to stable): the next *Update* installs that
channel's build, which keeps updating from its own channel. To install one directly, set
`TAIKO_RS_CHANNEL=dev` for the install script (`$env:TAIKO_RS_CHANNEL="dev"; irm … | iex` on
Windows, `curl … | TAIKO_RS_CHANNEL=dev sh` on Linux).

## Controls

| Key | Action |
| --- | --- |
| D / F / J / K | left rim (kat) / left centre (don) / right centre / right rim |
| Enter, ↑/↓, ←/→ | play, select difficulty, jump between sets |
| type, Backspace | search |
| Tab | switch between the songs and settings |
| F1 / the Mods button | mod select (song select; the host in a multiplayer lobby) |
| [ / ] (Shift: ×5) | speed (rate) −/+ 0.05× on song select; host sets the match rate in the lobby |
| F5 / F6 (rebindable) | previous / next playfield resolution preset, anywhere |
| right mouse (hold and move, song select) | fly through the song list like osu!: the pointer's height is that far through the whole list, and the selection stays |
| right click on a song / difficulty | menu: hide that difficulty or the whole song from the list (only in taiko.rs, files stay; Settings → *Hidden maps* brings them all back) |
| left mouse (hold and drag, song select) | drag the song list up and down; a click without dragging selects / plays as before |
| mouse (in game) | drag inside the playfield to move it, drag its edges/corners to resize it, wheel to scale it |
| Space | skip intro |
| Tab (in game) | hide / show the map's name and the offset/UR line (remembered) |
| Esc (in game) | pause menu: continue, retry, playfield size, settings, quit; Esc again resumes after a short countdown (Settings → *Resume delay*, 0–3 s) |
| F2 / Shift+F2 | random song / back to the previous random pick (song select) |
| Ctrl+← / → | seek the song select preview ±5 s |
| Shift+Enter | play the selected map from the start point picked on its timeline |
| Ctrl+Enter / click the autoplay box | fullscreen preview (song select); P in the multiplayer lobby |
| Alt + wheel | overall volume (anywhere); move the pointer onto the music or hitsounds note to turn that one instead, without Alt, or pick it with Alt + Left/Right |
| Alt + Up/Down | turns the volume picked like Alt + wheel (held, it keeps turning) |
| no key by default: Settings > Input | apply the live offset suggestion to this map (with Shift: to the global offset) |
| `` ` `` or Ctrl+R | restart map; disable *Gameplay → Instant restart* to hold the shortcut for a two-second fade while play continues; releasing cancels and fades back in. The pause menu’s Restart button always restarts immediately |
| Esc (song select) | clear search / quit |
| - / = (Shift: ×5) | offset −/+ 1 ms: this map's own during a song or on its results, else the global one |
| Ctrl + - / = (Shift: ×5) | visual offset −/+ 1 ms (notes drawn later / earlier; judging unchanged) |
| F3 / F4 | scroll speed (1.00x = osu!'s) |
| F7 | gameplay present mode: vsync → mailbox → immediate (menus stay on vsync by default) |
| F8 | FPS cap for mailbox/immediate: unlimited, 2000, 1000, 500, 240, 144, 60 |
| F10 / F11 | FPS overlay / fullscreen (the game starts fullscreen; F11 or Alt+Enter switches back to the previous window size) |

Control bindings in Settings → Input accept Ctrl, Alt, Shift and Super (Cmd on macOS,
Windows on Windows), including combinations of modifiers. The interface toggle and
playfield preset controls support the same combinations. Don/Kat remain single keys.
Existing key settings keep their meanings. Fullscreen retains F11 and adds Alt+Enter
until the Fullscreen control is reassigned or disabled.

Focused text fields show a vertical insertion caret even when empty; pointing at a text
field uses the system I-beam pointer. Left/Right and Home/End move the caret; Shift selects,
and Ctrl+Left/Right (Option on macOS) moves by words. Click to place the caret or drag to
select. Ctrl/Cmd+A/C/X/V select all, copy, cut and paste; Ctrl/Cmd+Z undoes changes and
Ctrl/Cmd+Shift+Z redoes them. Long text scrolls to keep the caret visible.

**Letterbox:** Settings > Video > *Letterbox* runs the whole game at a resolution of your own in
fullscreen, black all round, moved anywhere on the screen. It lists every mode the monitor reports,
custom ones from the graphics driver included, and any size can be typed.

**Mouse:** everything can also be clicked. The back button at the top leaves a screen and the
buttons along the bottom of song select open the others (Settings > System > *Legacy menu* brings
back the old tabs, without the main menu); in the song list the
first click selects a song or difficulty and clicking the selected difficulty plays it; settings
rows select on the first click and toggle/open on the second, and `<` / `>` step values; the pause
menu follows the pointer; results, calibration and the multiplayer menu, lobby and results have
buttons (each shows its key). The pointer is a small pixel arrowhead in the game's colours (it turns
red over buttons and becomes an I-beam over text fields); during play it hides itself after a second without moving.

**Animations** (Settings → Video → *UI animations*, on by default): screens fade in, the tab and
selection highlights glide, a song's difficulties slide open, settings scroll smoothly, the pause
menu slides in, results count up with the grade popping in, toasts and the volume overlay slide,
and the preview fades in on a new map. Gameplay itself is never animated or delayed by this.

At startup a short **splash** plays (about 2.5 s), timed to its own voice clip: the screen powers
on like a CRT, a boot log types out what is really starting (GPU, audio device, songs found, skin),
a pixel portrait (one of nine, picked at random each start) assembles from don/kat coloured pixels and takes drum hits on the voice, *taiko.rs*
drops in syllable by syllable, the hiss glitches the picture, a loading bar fills to READY and the
screen powers off into song select, whose preview music waits until then. Effects follow the clip's
loudness. Any key or click skips it; Settings → Video → *Startup splash* turns it off.

Everything is adjustable in the **Settings** tab, split into sections in a sidebar (Gameplay, Playfield, Input, Offset, Audio, Video, Skin; PgUp/PgDn or click to switch) (scroll speed, offset, key bindings, converts,
volumes, audio buffer, present mode, FPS cap, overlay, fullscreen) and saved
immediately to `~/.config/taiko-rs/config.txt` (Windows: `%APPDATA%\taiko-rs\config.txt`). Losing window focus mid-song pauses the game. The results screen shows UR and mean hit error and tells
you which way to move the offset.

## Song select

Songs are grouped: each beatmap set is one row, and the selected set expands to its difficulties,
ordered by star rating. Star ratings are osu!'s own (via [rosu-pp](https://github.com/MaxOhn/rosu-pp),
a precise port of lazer's calculator, converts included) at the current speed rate, coloured like
osu!'s spectrum and calculated in the background for the selected song. Up/Down move through the
selected song's difficulties and on into the next or previous song; Left/Right, PgUp/PgDn (5 songs)
and Home/End jump between songs. A song opens on the difficulty you last picked in it, else its
hardest. The wheel, the scrollbar, dragging the list and holding the right mouse button all move
the list without touching the selection, through every heading; a click picks a song, and any
navigation key or the button at the bottom of the list goes back to the selected one. The selected map's background fills the screen behind the menu, its music plays from the
map's preview point (looping), and the panel on the right shows its details (OD, BPM, length,
note counts) above a live autoplay preview synced to that music, and a difficulty timeline like
lazer's song progress graph: osu!'s strain over the whole map (kiai tinted, preview point and
playhead marked, densest second called out). Click or drag on it, use the wheel over it, or
Ctrl+←/→ to seek the music and autoplay to any part of the map. Wherever you last scrolled to is
remembered (a blue flag): **Play from 1:23** under the timeline (or Shift+Enter) starts the map there,
with the music two seconds earlier and only the notes from that point on counting; retry keeps the
start point. F2 picks a random song; the game also starts on a random one. Text is drawn with a
built-in pixel font covering ASCII, Cyrillic, Japanese and Chinese. Song titles and artists show
romanised, as osu! lists them; **Settings > Library > Original names** shows them in their own
script (`TitleUnicode` / `ArtistUnicode`) instead. Search finds a song by either.

**Local scores and replays:** every finished play (not autoplay or a play from a start point) is
saved as a replay in `replays/` in the config folder. The results screen tells you where it
ranks among your scores on that map and has **Watch replay (R)**; song select lists the map's
best local scores under the preview panel, and clicking one plays its replay. Replays store the
map time each hit was judged at (plus the speed), so watching one
reproduces the play exactly, whatever the offset. While watching, a timeline along the bottom
of the screen jumps anywhere in the play (click or drag it), and Left/Right skip 5 seconds back
or forward (Shift: 15).

**Replay videos:** *Export video (V)* on the results screen, or the *video* button on a score in
song select's leaderboard (no need to watch it first), opens a video editor for that play:
the replay at the timeline cursor (Space plays it with sound, click/drag the timeline or
Left/Right to move), **I** / **O** set where the video starts and ends, the crop is dragged on
the frame (edges resize) or picked with **C** (full, lane, square, vertical), **Z** the frame size
(720p/1080p/1440p), **F** the frame rate, **H** hitsounds. **Enter** renders it frame by frame
offscreen (with the music and the hitsounds as they were judged) into an MP4 in the `videos`
folder next to the config; once it's saved, **Show in folder (S)** opens the file manager with
the video selected. Needs [ffmpeg](https://ffmpeg.org) on the PATH (Windows:
`winget install ffmpeg`).

**Sorting and collections:** the *Sort* button next to the search box (or Ctrl+S, Shift for
backwards) orders songs by artist, title, difficulty, length, BPM, recently played or date added;
a song goes by its hardest / longest / most recently played difficulty. Difficulty, length and BPM
come from a background pass over the library (osu!'s star ratings via rosu-pp, like the pills)
that is cached, so only new maps are analysed on later starts; the header shows its progress.
"Recently played" combines plays in taiko.rs with osu! stable's own history from `osu!.db`.

**Collections:** the *Collection* button (or Ctrl+L) lists them, to show just one. Make your own
there (*+ New collection*), or put the selected difficulty in one with Ctrl+K or a song's
right-click menu (*Collect [difficulty]*, or *Collect* the whole song; a long press on a phone);
picking one it's in already takes it out. In the list, F2 renames, Del deletes (the maps stay),
Ctrl+Up/Down moves, and Tab or a row's *...* lists all of that. If an osu! stable install owns the
Songs folder, its collections (`collection.db`) are listed after yours, marked *osu!*: they're
osu!'s (changes made in osu! show up here) and can be copied to yours to change them. A map that's not
here (deleted, or never downloaded) stays in the collection, counted as *not here*: its list
downloads their sets. A map of yours that was updated or moved is followed to its new file. *Export my collections
to osu!* (at the end of the list, with an osu! install) puts yours into osu!'s `collection.db`
while osu! is closed: osu!'s stay as they are, one with the same name gains your maps, and the old
file is kept as `collection.db.bak`. All are kept
in `taiko.db`. The search takes them too: `collection="warm up"` (any case), `collection!=dans`, and
`collection=none` for the maps in none, with the other filters and the collection picked.

**Fullscreen preview:** click the autoplay box (or Ctrl+Enter) to watch the autoplay over the
whole screen, drawn in your playfield area so you can move and resize it right there (drag, drag
the edges, wheel; F5/F6 or the *Playfield* button for presets) and see how it will look. It is marked as a preview (blue frame,
PREVIEW header, no score) and has the full-width timeline: click to seek and pick a start point,
then Enter or **Play from 1:23**. Esc goes back. Both previews play at the selected speed rate
(music and autoplay; changing it carries on from the same point), and the match rate in the lobby. In a multiplayer lobby, P opens the same preview
of the lobby map; the host's button is **Start the match from 1:23**, which sets where everyone's
match starts (shown next to the map; players re-ready, as after a rate change). The lobby also
plays the lobby map's music. The background also shows behind
the lane during play, darkened by Settings → *Background dim*. *Dim to black* (on by default)
darkens it to pure black, and makes everything behind the playfield black when there's no
background or a playfield area smaller than the screen; off, those take the interface's grey.

## Mods

**F1** (or the *Mods* button next to *Sort*) on song select opens the mod select: five columns of
mods to switch on and off (click, or arrows + Space; Backspace clears them, F1 / Esc closes). The
picked mods stay on until you change them (`mods =` in the config), show on the Mods button, in
play under the accuracy, on the results screen and on your local scores. Mods that can't go
together switch each other off (EZ/HR, DT/HT/NC/DC/WU/WD, SD/PF/NF, HD/Sudden/Memory, ...).

**HP:** like osu!lazer's taiko, the HP bar (under the score) starts empty, fills as you hit and
drains on misses; a play that ends with it under half (the mark) is **failed**: grade F, and like
osu! the score and replay aren't kept. A play from a start point never fails on HP.

| | Mod | What it does |
|---|---|---|
| EZ | Easy | OD ×0.5, notes 0.8× as fast, a kinder HP bar (score ×0.5) |
| NF | No Fail | can't fail (×0.5) |
| HT / DC | Half Time / Daycore | 0.75× speed, same pitch / lower pitch (×0.3) |
| HA | Half Notes | every other don/kat removed (×0.5) |
| NB | No Finishers | big notes become normal ones |
| HR | Hard Rock | OD ×1.4, notes 1.87× as fast (osu!lazer's taiko factor), a stricter HP bar (×1.06) |
| SD / PF | Sudden Death / Perfect | the first miss / anything but a GREAT fails the play at once |
| DT / NC | Double Time / Nightcore | 1.5× speed, same pitch / higher pitch (×1.12) |
| HD | Hidden | notes fade out over the first 37.5% of their way in, like osu!lazer (×1.06) |
| FL | Flashlight | only a circle around the drum is lit; smaller at 100 and 200 combo (×1.12) |
| PR | Precise | OD +2 |
| GN | Great or Nothing | an OK counts as a miss |
| RX | Relax | colours don't matter: any key hits any note (not saved) |
| AT | Autoplay | the map plays itself (not saved) |
| SW / RD | Swap / Random | dons ↔ kats / every note a random colour (the same each play) |
| CS | Constant Speed | every note scrolls at the map's usual speed: no SV changes |
| AL | Alternate | the same hand can't hit twice in a row (a 2 s pause frees it) |
| WU / WD | Wind Up / Wind Down | the song speeds up to 1.5× / slows down to 0.75× of your speed from the first note to the last |
| AB | All Big | every don and kat is big |
| AC / BR | Accel / Brake | notes start slow and rush in near the drum / fly in fast and brake |
| WV | Wave | note speed swells and falls along the song (±35%) |
| PU / ST | Pulse / Stutter | far notes jump forward on every beat / hold for half a beat, then catch up (each still reaches the drum exactly on time) |
| CH | SV Chaos | every note its own speed (±30%): they overtake each other |
| CR | Combo Rush | +5% note speed per 50 combo, back to normal on a miss |
| KB | Kiai Boost | notes in kiai time 1.3× as fast |
| FN | Finale | the last 15% of the map 1.5× as fast |
| SU | Sudden | notes only show up close to the drum |
| BL | Blink | approaching notes vanish on the second half of every beat |
| BO | Blackout | kiai time turns the lights off but around the drum |
| SP | Spotlight | a Flashlight that breathes with the beat |
| CL | Colorless | dons and kats look the same |
| MM | Memory | notes only shown for the first 15 seconds |
| MR | Mirror | the lane is flipped: notes come from the left |
| DK / EQ / ZM | Drunk / Earthquake / Zoom | the lane sways / shakes on big hits / pulses bigger on the beat |

The scroll and visual mods only change where and how notes are drawn; judging always uses the
real note times. In multiplayer the host's mods (F1 in the lobby) apply to everyone; replays,
spectating and friends watching you play use the mods the play had.

## Playfield size and speed

- **Playfield area:** gameplay can run in a smaller "window" inside a fullscreen game, handy on big
  monitors. The lane, notes and drum are laid out inside the area as if it were the window, and
  clipped to it; the HUD (score, accuracy, hit error meter, map info, pause menu, multiplayer
  scoreboard) stays where it is on the screen, so moving or resizing the area never touches it. During play, drag inside it to move it,
  drag an edge or corner to resize it (the cursor changes like on a window frame) and use the
  wheel to scale it. Settings → *Playfield area* opens an editor with a sample playfield (mouse,
  or arrows to move / Shift+arrows to resize, R for full screen); *Reset playfield area* restores
  full screen. While dragging, the area snaps to the screen's edges and centre lines (guides are
  shown; hold Shift to place freely). *Playfield preset* (Enter opens a list grouped by aspect
  ratio, largest first; or F5/F6 anywhere, `[` / `]` in the editor) sizes it like a window of a
  given resolution, centred: your monitor's modes plus common ones such as 1280x720, 1024x768 and
  800x600. The playfield's resolution is shown in the bottom-right corner during play (Settings →
  *Show playfield size*); click it, or choose *Playfield size* in the pause menu, to pick a preset
  from the same list mid-game. Your own sizes go in its **Saved** group at the top: **S** (or
  *+ Save current*) saves the playfield's current size, e.g. one you dragged it to, **A** (*+ Add
  size*) types one in (`1280x720`), and on a saved size **E** edits it, **Del** deletes it and
  **Shift+Up/Down** moves it (or the *up* / *down* / *edit* / *del* buttons on the row). They're kept in
  that order in `saved_presets` in the config and come first for F5/F6 too; one bigger than the
  window says *too big*.
- **Speed (rate):** 0.50×–2.00× in 0.05× steps (`[` / `]` on song select, Shift for 0.25×, or
  Settings → *Speed*). With *Rate keeps pitch* on (default) the music is time-stretched (WSOLA) so
  it sounds normal, like osu!'s DT/HT; off, it is resampled and the pitch follows the speed
  (nightcore-style). As in osu!, hit windows stay in map time, so faster is harder; offset, UR
  and the offset suggestion stay in real milliseconds. In multiplayer the host's rate applies to
  the match.

## Offset calibration

Settings → **Offset calibration** plays a generated click track (tempo set by **Calibration tempo**,
60–240 BPM) with a centre note exactly on every click, sample-accurate. Hit F/J along with the
clicks; your own hitsounds are muted so you sync to the click, and **H** hides the notes to
calibrate purely by ear. The overlay shows your average error and the suggested offset live; at
the end (or **Enter** to finish early) you get the result, using a median-filtered average that
ignores stray taps, with **Enter** to apply, **R** to retry (Left/Right changes the tempo) and
**Esc** to discard.

You can also skip calibration: while playing any map, the line under the hit error meter shows
your average error with its 95% margin, your current UR, and a suggested offset. It is scaled to
your consistency: the window grows until the average is known to about ±3 ms (≈40 hits at UR 100,
≈100 at UR 150, up to 200), it only flags an offset problem when the error exceeds that margin,
and noisy estimates suggest a proportionally smaller change. Press **O**
to apply it on the spot; hits recorded before the change are re-expressed under the new offset,
so the suggestion settles instead of overshooting. Toggle it with Settings → Live offset suggestion.

**Per-map offsets.** The offset from calibration (and Settings → Audio offset) is global. Each map
can have its own offset on top, like osu!'s local offset: during a song or on its results, **-** /
**=** (Shift ×5) change that map's offset. The hotkey "Song: apply offset suggestion" has no key
until you give it one: it applies the live suggestion to the map, and with Shift to the global
offset, for when every map suggests the same. The
map's offset shows in song select next to its length; they're saved in `map_offsets.tsv` in the
config folder. In menus, - / = change the global offset.

Where music timing could differ from osu!: map audio is decoded to the same sample as BASS (the
library osu! uses) for MP3s with a LAME header and for OGG; MP3s without one start where BASS's
"old gaps" mode puts them (what osu!lazer uses to match osu!stable). Old maps (`osu file format`
v4 and below) get osu!'s implicit +24 ms. Each mapper's own timing is what per-map offsets are for.

**Visual offset.** The game clock follows the music as you hear it (the audio device's latency is
measured and taken off), but a frame still takes a while to reach your eyes (compositor, monitor),
so without help notes reach the drum a bit after the beat. osu! compensates neither, and its two
lags roughly cancel out. Settings → Offset → **Visual offset** (or **Ctrl + - / =** in a song)
draws the lane that many ms ahead, so notes cross the drum on the beat. Judging stays on the
audio. Calibrate the audio offset by ear first (**H** hides the notes), then raise the visual
offset until notes land on the clicks.

## Skins

Settings → Skin → **Skin** (Enter or click opens a list of every installed skin; Left/Right step through them) picks an osu! skin from osu!'s `Skins` folder (next to its
Songs folder) or from taiko.rs's own, `~/.local/share/taiko-rs/Skins` / `%APPDATA%\taiko-rs\Skins`
(*Skins folder* opens it; `.osk` files dropped there are unpacked on their own).

Its notes replace the drawn ones: `taikohitcircle` / `taikobigcircle` tinted red or blue with
`taikohitcircleoverlay` / `taikobigcircleoverlay` on top (`@2x` preferred), packed into one
texture so a frame is still a single draw call. Its taiko hitsounds replace the built-in ones: `taiko-normal-hitnormal` (don), `taiko-normal-hitclap` or
`-hitwhistle` (kat) and `taiko-normal-hitfinish`, played on top for big notes, and `combobreak`,
played (loud, well above the hitsounds) when a miss breaks a combo of 20 or more. Anything the skin doesn't have stays built-in (the
built-in sounds come from the quassbot v2 skin); an empty file mutes that sound, like in osu!.

Everything else on the playfield and the interface can come from the skin too. **Skin parts**
(Settings → Skin) lists them, and each can come from the skin picked above, the built-in look, or
any other installed skin, so skins mix: one skin's notes with another's drum and a third's
hitsounds. By default only the notes, drumrolls, swells, hitsounds and the Overtime scare follow the skin; the rest
stays built-in until it's switched over. The parts and the images they use:

| Part | Images |
| --- | --- |
| Notes | `taikohitcircle`, `taikobigcircle` and their overlays |
| Drumrolls | `taiko-roll-middle`, `taiko-roll-end`, `sliderscorepoint` (ticks) |
| Swells | `spinner-warning`, `spinner-circle`, `spinner-approachcircle` |
| Hit target | `approachcircle`, `taikobigcircle` |
| Lane and barlines | `taiko-bar-right`, `taiko-bar-right-glow` (kiai), `taiko-barline` |
| Drum | `taiko-bar-left`, `taiko-drum-inner`, `taiko-drum-outer` (mirrored for the other half; skins older than version 2.1 get their older layout) |
| Judgements | `taiko-hit300`, `taiko-hit100`, `taiko-hit0`, in the hit target |
| Score and accuracy | the score font (`ScorePrefix` and `ScoreOverlap` in skin.ini, digits, `-percent`, `-dot`) |
| Combo | the combo font (`ComboPrefix`, `ComboOverlap`), on the drum |
| Health bar | `scorebar-bg`, `scorebar-colour`, top left at their own size like osu! |
| Hitsounds | as above |
| Overtime scare | `overtime.png`, or an animation: `overtime-0.png`, `overtime-1.png`... or `overtime.gif` (8 frames at most, spread over it); and `overtime.wav` / `.ogg` / `.mp3` for the scream (5 s at most). It lunges in like the built-in bear, filling the screen's height |

Each image the chosen skin lacks is drawn the built-in way, and a font missing a digit isn't used.
In the config these are `skin_part = <part> = <skin folder>` lines (`<main>` for the skin picked,
`<built-in>` for none), written only for parts not where they'd be by default.

Hitsounds play at the volume of the map's timing point (red or green line) at the moment of the
hit, like in osu!, times the hitsound volume setting.

## Downloading maps

The **DOWNLOAD** tab (or Ctrl+D on song select) searches the public osu! mirrors
[osu.direct](https://osu.direct) and [catboy.best](https://catboy.best) (the second is tried when
the first fails) for taiko maps (sets with taiko difficulties; only those are shown): type an
artist, title or mapper. Like the osu! website, the **Status** drop-down under the search box picks
*Has leaderboard* (ranked, approved, qualified and loved; the default), *Ranked*, *Qualified*,
*Loved*, *Pending*, *WIP*, *Graveyard* or *Any*, and **Sort** orders by relevance, title, artist,
difficulty, ranked date, rating, plays or favourites; the arrow next to it flips the direction
(Ctrl+Left/Right and Ctrl+Up/Down step through them too). With no text, newest ranked first.

Each result is a card: the set's cover, its title, artist and mapper, its status, a dot per taiko
difficulty in its star colour (the previewed one ringed) and the star range. The wheel scrolls the
list without moving the selection; more results load as you get near the end. Enter, or the
*Download* button, fetches the `.osz` with a progress bar and unpacks it into your Songs folder as
`<set id> <artist> - <title>/` (the first folder being scanned, else
`~/.local/share/taiko-rs/Songs` / `%APPDATA%\taiko-rs\Songs`, which is scanned at startup). The set
shows up in the song list right away; a set you have shows *Play* instead, which (like Enter) goes
to it in song select. While anything downloads, a **Downloads** panel under the list shows each
one's progress with an *x* to stop it; a download that failed stays there with why, *Retry* and
an *x* to forget it. A mirror that's busy (osu.direct's passing 503s, catboy.best's rate limit) is
asked again a few seconds later, up to three times; one that doesn't have the set (404) isn't.

Before downloading, the selected result is previewed on the right like in song select: its cover
as the background, details, star rating, difficulty timeline and the autoplay, with osu!'s ~10 s
music clip from the preview point (so the autoplay is in sync there). Left/Right switches between
the set's taiko difficulties (the hardest is shown first). Only that difficulty's `.osu`, the clip
and the cover are fetched, and cached.

### taiko.rs custom maps

The **osu! / taiko.rs** switch right of the search box (Ctrl+Tab) lists the custom maps sent to the
[taiko.rs website](https://rstaiko.auneu.space/custom) from the editor instead: *Custom approved*
(they give pp) or *All custom*, ordered by relevance (newest first with no text), title, artist,
last update or downloads. Search matches the song, the mapper or who sent it. Each row says
whether the set is approved, with its difficulties, downloads and size. The preview fetches the
whole set from the website (custom sets have no single difficulty to fetch) and works out its
star rating here; *Download* then unpacks that same archive into `c<number> <artist> - <title>/`,
so a custom set is never taken for the osu! set with the same number. The set carries the
website's `taiko-rs.custom` file, so song select shows it as CUSTOM or CUSTOM APPROVED at once and
the tab says *installed* for it from then on.

*Loved here* lists the osu! sets that taiko.rs's loved nominators have loved
([the loved page](https://rstaiko.auneu.space/loved)): they give pp on taiko.rs whatever their
status on osu!. The server says which sets they are; their details come from the osu! mirrors, one
set at a time under the mirrors' rate limits, so the first load takes a while and the list fills
in as it goes (the count above it says how far). Each set's details are kept in the cache folder
(`loved-sets/`) for a week, so later loads only ask for newly loved sets. These are ordinary osu!
sets: the osu! orders, preview and download all work as on the osu! side, and an osu! search tags
any set loved here with *loved here*.

## Multiplayer

The **MULTIPLAYER** tab has two columns: **ONLINE** (lobbies on the taiko.rs server, no open
port needed) and **DIRECT (P2P)** (one player hosts on their own port), which still works when
the server is down.

**Online:** create an account (username: 3-16 letters, digits, `_` or `-`; password: at least
6 characters) or log in; the game remembers the session. Then *HOST AN ONLINE LOBBY*, or pick
one of the listed lobbies (title, host, players, map, whether a match is on; refreshed every few
seconds, **F5** to refresh now) and press Enter or click it. In online lobbies everyone shows
up under their account name; everything else (map transfer from the host, make host,
spectating, results) works as below. A lobby closes once it has been empty for 20 s. The
server is `online_server` in the config (default `jashincraft.space:7800`); accounts are only
used for multiplayer for now.

**Direct** (default port **7777**):

- **Host:** set your name and port, choose *HOST A GAME*. Friends need your public IP and the
  port must be reachable (port-forwarded / open). In the lobby press **M** to pick the map from
  your song list, **Space** to ready up, **Enter** to start once players are ready.
- **Join:** type the host's `ip` or `ip:port` and choose *JOIN GAME*; **Space** to ready up.
- **Make host:** the host can click *make host* on another player's row to hand over the host
  role (picking the map, rate and start point, starting the match). If that player leaves, the
  role goes back to whoever opened the room; only the room's owner closes it with Esc.
- **Spectator:** in the lobby, **S** switches you between playing and spectating; a spectator
  isn't readied and watches every match from its start.

Maps are matched by a hash of the `.osu` file, so everyone needs the same difficulty in their
Songs folder (players without it show "no map"). A player missing the map gets a **Get it from
the host (D)** button in the lobby: it copies the host's own set folder through the room
connection (fast, and works for unsubmitted or edited maps too; lobby only). If the host can't
send it, or with **From the mirrors (M)** / Shift+D, the set is fetched from the mirrors instead
(by its set ID, else by searching for it). Each client syncs its clock to the host with
pings, and the song starts at a shared instant 3 s after everyone has loaded. During the match a
live scoreboard shows everyone's score, accuracy and combo; there is no pause (Esc twice
forfeits). Results show score, accuracy, max combo, judgements and UR for everyone.

**Spectating:** spectators (see above) start watching when the match starts; when a match is
already running, anyone in the lobby who has the map can press **Spectate (S)** to join it. Players stream the presses they're judged on to the room, which keeps the
match's log, so a spectator joining late catches up; the spectator plays the map 1.5 s behind
live with every player's presses fed in. Left/Right
switches between players, A shows everyone stacked with their scores, Esc goes back to the lobby.
When the players skip the intro, the spectator skips it too. Spectating always uses vsync.

### Friends, chat and watching

While logged in (MULTIPLAYER → ONLINE), **F9** (or the *friends* chip top right in the menus)
opens a translucent overlay over whatever screen is up, including while spectating or watching
(never over your own play). It has three tabs (Tab / Shift+Tab or click), and the top right corner
shows how many players are online on the server (green dot; also on the chip):

- **FRIENDS:** your friends, requests and conversations (below).
- **PLAYERS:** everyone online, with what they're doing. Type to search by name; **+ friend** /
  Enter sends a friend request, **accept** takes theirs, **chat** opens the conversation with a
  friend.
- **CHAT:** the global chat, with everyone online (the last 100 lines are kept on the server while
  it runs and shown when you connect). Wheel or PgUp / PgDn scrolls back. New lines count on the
  tab; a line with your name in it also pops up a notification.

- **Add friend:** type a name on the first row and press Enter. They get a request (notification
  and a row in their list) to accept or decline; once both agree you're friends.
- **Friends** are listed online first, with what they're doing (in the menus, playing a map, in
  a lobby, in a match, watching someone). **watch** / Ctrl+W on a friend playing solo, **join** /
  Ctrl+J on a friend in an online lobby, Del removes a friend.
- **Chat:** select a friend and type; Enter sends. No lobby needed; messages reach them on any
  screen (the last 100 per friend are kept on the server while it runs and shown when you come
  online). In a lobby there's also **# lobby chat**, whose latest lines show on the lobby screen.
- **Notifications** (top right, a few seconds, held back during songs): new messages, friend
  requests, a friend coming online, a friend starting a map (click to watch). Unread counts show
  on the chip.
- **Watching a solo play:** your presses stream to the server while you play (friends only can
  watch). The watcher plays the map 2 s behind you, holds while you pause, follows skips and
  retries, and downloads the map from the mirrors first if they don't have it. Esc stops.

Everything typed can be Cyrillic, except account names (Latin letters, digits, `_`, `-`).

## Discord status

While Discord is running, your status shows *Playing taiko.rs* with what you're doing: the map
(with stars and speed) while playing, paused or watching a replay; the multiplayer lobby, match
or who you're spectating; song select, downloads, settings or the video editor; and how long
you've been at it. It talks to Discord's local IPC socket directly (the desktop app, Flatpak,
Snap and Vesktop are found), reconnects if Discord starts later, and clears the status when the
game closes. Turn it off in Settings → Video → *Discord status* (`discord_presence = false`);
`discord_app_id` points it at your own Discord application.

## Frame pacing on Wayland

Settings → *Present mode (gameplay)* applies during songs; with *Menus use vsync* (default) song
select, its autoplay preview, settings and results always use vsync.

**Use vsync (the default).** A Wayland compositor shows exactly one frame per refresh no matter
how many you render, so mailbox/immediate don't put more frames on screen: the compositor picks
whichever frame finished last, whose age is random each refresh (visible judder), and thousands
of buffer commits per second compete with the compositor for the GPU — especially on an iGPU.
Immediate only tears (the one real latency win) in fullscreen.

Judging never depends on the frame rate: keys are timestamped on their own thread and audio is
the clock, so vsync costs no accuracy.

If you do use mailbox, cap it (F8) to a few times your refresh rate; the limiter sleeps and then
spins so frames stay evenly spaced.

## Diagnostics

- `TAIKO_STATS=1` prints frame-time percentiles, clock-vs-wall-time jitter, clock-vs-audio
  drift and how long each frame blocked in acquire/present after each play.
- `TAIKO_PROFILE=1` prints the frame rate, CPU time to build a frame, submit time and shape
  count every 2 seconds, in any screen (try with menus off vsync to see the uncapped rate).
- `TAIKO_SHOTS=/dir:1000,5000` saves PNG screenshots at those gameplay times (plus the select
  and results screens); `TAIKO_EXIT_AFTER=1` quits after the results screenshot.
- `TAIKO_INPUT=2000:Tab,3000:Enter` injects key presses and `TAIKO_WALL_SHOTS=1500,2500` takes
  screenshots at wall-clock ms after launch, for scripted UI tests.

## Layout

| File | |
| --- | --- |
| `crates/taiko-logic` | the game's rules without the client: maps, mods, the play itself, star ratings and pp, Defense, tko's model and runtime, the font, autoplay, the clock (the client re-exports each module under its old name) |
| `crates/taiko-logic/src/beatmap.rs` | `.osu` parser, timing/SV control points, taiko conversion, barlines |
| `src/audio.rs` | decode (symphonia) + resample, cpal/PipeWire output, mixer, built-in hitsounds |
| `crates/taiko-logic/src/clock.rs` | audio-slaved smooth game clock |
| `crates/taiko-logic/src/sim.rs` | the play: judging, scoring, HP, autoplay, Defense (and what the mods do to them) |
| `crates/taiko-logic/src/sim/setup.rs` | a map made ready to play: the mods' changes to notes and speeds, Multiverse focus, Roulette |
| `crates/taiko-logic/src/sim/rails.rs` | the rails mods' lane shapes and the path along one |
| `crates/taiko-logic/src/stars.rs`, `pp.rs` | star ratings and pp (rosu-pp), with the mods' own factors |
| `src/game.rs` | the play as the client shows it: re-exports `taiko_logic::sim`, keeps the frame's look and note colours |
| `src/game/field.rs` | drawing the playfield: lane, notes, drum, judgements, the mods' looks |
| `src/game/hud_draw.rs` | drawing the HUD parts (score, combo, HP, accuracy, hit error) and the pause menu |
| `crates/taiko-logic/src/mods.rs` | the mods: list, conflicts, multipliers, speed changes (Wind Up/Down time map) |
| `src/render.rs` | wgpu SDF shape renderer, skin images, text, present mode handling |
| `src/ui.rs` | song select and results screens |
| `src/settings.rs` | settings tab items and layout, tab bar |
| `src/calibrate.rs` | offset calibration: overlay and result screen (the estimate: `taiko_logic::calibrate`) |
| `crates/taiko-proto` | what the game and the server both speak: `net`, `online`, `tls`, `lang` (`tr!`), `changelog_entry` (the client and the server re-export each module under its old name) |
| `crates/taiko-proto/src/net.rs` | multiplayer protocol, room server, client with clock sync |
| `src/multiplayer.rs` | multiplayer session, menu, lobby, scoreboard and results screens |
| `crates/taiko-proto/src/online.rs` | online server protocol (accounts, lobby list) and the game's side of it |
| `crates/taiko-recalc` | `taiko-recalc` (also `taiko-rs --recalc-pp`): the server's plays worked out again from its `scores.jsonl` and the maps |
| `src/collections.rs` | collections: the player's own and osu!'s (mirrored from `collection.db` when it changes) in `taiko.db`, each map kept by MD5 plus folder, file, IDs and difficulty name, and found in the library by those |
| `src/store.rs` | the player's data in SQLite (`taiko.db` in the data folder): scores, last plays, hidden maps, per-map offsets, maps with their skin off, favourites, each set's status on osu!, collections; the schema's versions in `src/store/N.sql`; the old text files are brought in once (`store/import.rs`) and still written for older builds |
| `src/library.rs` | Songs folder / `.osz` and `.rsz` scanning |
| `src/logo.rs` | the logo: window icon, top bar |
| `src/skin.rs` | osu! skins: listing, `.osk` unpacking, skin parts and where each comes from, the image atlas, fonts, hitsounds |
| `src/preview.rs` | song select preview: music, autoplay, background, difficulty timeline |
| `src/discord.rs` | Discord Rich Presence over the local IPC socket / pipe |
| `src/download.rs` | mirror search and `.osz` downloads (osu.direct, catboy.best) |
| `src/browse.rs` | the Download tab (osu! mirrors, or the taiko.rs website's custom maps) |
| `vendor/cpal` | cpal 0.18.2 with one fix: WASAPI counted the stream latency twice in its playback timestamps (Windows players needed a much lower offset) |
