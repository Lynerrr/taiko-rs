# Client regression tests

The client has a regression suite in `src/regression/`. It pins down how the game behaves
today, so that a refactor or a new feature can't quietly change gameplay, scoring, file formats,
the network protocol or the screens. It runs with the other tests (`cargo nextest run`) and in CI on
every pull request. The online server is not covered here: it lives in its own repository.

## Running it

```sh
# The whole client suite, regression tests included (what CI runs):
cargo nextest run --locked --all-targets

# Only the regression suite (a few seconds):
cargo nextest run --locked --lib regression::

# One area:
cargo nextest run --locked --lib regression::gameplay
```

The `screens`, `phone` and `clicks` modules run only on Linux. Passing this suite on
macOS or Windows does not check their golden files. Run UI snapshot checks on Linux
(a Linux container works). For intended changes, bless on Linux, review the `.snap`
diffs, then rerun without `TAIKO_BLESS`. The CI command is
`cargo nextest run --cargo-profile ci-test --locked --lib regression::`.

## What it covers

| Module | What is checked |
| --- | --- |
| `gameplay` | Judging (Great/OK/Miss boundaries for every OD, rule and rate), combo, score, accuracy, HP and failing, drumrolls, swells, big notes, all 79 mods alone and in common combinations, Sudden Death / Perfect / No Fail, autoplay, practice from the middle, every replay version's rules, and judging that doesn't depend on the frame rate |
| `scoring` | Star rating by rate and mods, pp and its breakdown, letters, levels, the weighted pp total, the mod cap, and results worked out again from a saved replay |
| `formats` | `.osu` parsing, including converts, mania, fake sliders, missing timing points, old versions, garbage lines, CRLF and BOM. Also the mod table (acronyms, names, multipliers, incompatibilities), mod lists, the replay JSON format and old replays, and `config.txt` round trips and defaults |
| `network` | The wire format of every room, online, social and mapping-session message, messages from older servers, chat and name cleaning, JSON-line framing, and the client against a scripted room: hello and clock sync, a whole match as a guest, lobby events (missing map, chat, skip votes, typed chat, rejection) and a dropped connection; a mapping session's connection, and an invited player joining one against a scripted server (fetching the set, editing, the session's end). Downloads against scripted mirrors: an archive of an older version of the set (files that aren't osu!'s) passed over for the next mirror's current one, a current first archive taken without asking the second mirror, a mirror's old description of the set not making a current archive look old, the closest archive unpacked when no mirror has the current version (each archive downloaded once, none left in the Songs folder), and the newest description of a set believed over the first |
| `flows` | Whole journeys with the keyboard: song select to loading, a play with the drum keys, results and back. Also live play judged the same as its replay, pausing, resuming, retrying and quitting, a Sudden Death fail, walking through every settings section, song select navigation and search, the top tabs, and a score the server never answered or couldn't take just now sent again once it is back, and one it refused not sent again |
| `screens` | Every screen as drawn: the texts on it, where they are and what can be clicked. That covers song select, the main menu and each of its items, every settings section, multiplayer, download, the editor home, the map editor alone and in a mapping session, the interface and playfield editors, the guide pages, play, pause and results, plus the main screens in Japanese and Russian. Linux only |
| `drawing` | What the playfield draws, shape by shape (kind, position, size, colours, in draw order, rounded): a dense stream before its first note, mid-stream with judgements showing and near its end, with no mods, Hidden, Hard Rock + Double Time and Multiverse. The screen goldens keep only texts and hit areas, so a note in the wrong place or colour shows up here |
| `phone` | The phone's interface (`mobile.rs`) on a 20:9 window: song select with and without mods, every settings section, the multiplayer menu, download and results, texts and hit areas as in `screens`. The phone layout is Android's; `mobile::phone_for_tests` switches it on for a test's own thread. Linux only |
| `select` | Song select's list without drawing it, on a varied made-up library: every sort that needs no background analysis (artist, title, HP, OD, date added, recently played) with its headings, converts on and off, searches (words, capitals, `od>7`, `hp<4`, `creator=`, non-Latin titles, nothing found), and moving with the keyboard between difficulties and songs |
| `clears` | Glowing clear lamps (failed, cleared, full combo and 100%), a collapsed song's lowest difficulty lamp, best results kept after failures and database upgrades, existing scores brought in without assisted plays, full plays and practice distinguished, replay watching and automatic retry, random unplayed and failed difficulties within the current selection with back history, and lamps and the progress dialog in every desktop layout and on a phone. Progress opens with its button or F4; Ctrl+F2 picks an unplayed chart and Ctrl+Shift+F2 a failed one. Practice, No Fail, Relax, Half, Autoplay and OD Override do not award lamps. Historical failures cannot be recovered because older builds did not save them |
| `lens` | Song select's lens on a library of osu!'s maps, taiko.rs's own and TJA charts (golden `lens-sources`, `lens-filters`): the source tabs (only with two sources or more, Ctrl and a digit picking them), each source's own sort, order and headings (TJA under its pack's folders and taiko.rs's maps by status the first time, osu! as all sources were), kept apart when switching, and one set of filters for every tab (golden `lens-filters-across-tabs`): the course filter only among TJA charts and the status filter everywhere else, a token only where its filter filters, each tab's count following the search and filters, the status choices those the tab's maps have, and each choice's count; the star bars counting what's listed, a bar then another keeping the span, the only bar clicked again any stars; TJA courses, osu! statuses, not played yet, the order under each heading and backwards, one list, reset; a token taken off; a length filter keeping nothing until lengths are known; the panel's keys (down, Enter, across the columns at about the same height, Esc) and the config keeping the source and every lens |
| `collections` | Collections in `taiko.db`: osu!'s brought in with what finds each map (osu!.db's folder, file, IDs, difficulty name; an MD5 osu!.db doesn't know kept alone) and read back after reopening; brought in again only when `collection.db` changed (collections gone, changed, made), kept when it's gone; the player's own listed first and left alone; a name or map twice comes in once; maps found where they were, else by beatmap ID, else by set and difficulty name, the rest counted missing; a version 2 database gains the tables and keeps its data. In song select (golden `collections-own`, `collections-copy`): Ctrl+L with none yet; a difficulty put in a new collection from the song menu, a second by a click, put in again taken out; a name taken already refused; an empty one made from the list; one shown, renamed with F2 while shown, moved with Ctrl+Up, its `...` list, Delete kept and then done; osu!'s copied to the player's own (a number after a name they have), F2 and Del doing nothing on osu!'s. The search: `collection="name"` any case, `!=`, `collection=none` and `!=none`, a name nobody has, with words and with a collection picked. Maps moved or updated followed to their new file and MD5 (by beatmap ID); the ones not here counted on the row (golden `collections-missing`), their sets offered for download once each, and none without a set ID. Export to osu!'s `collection.db`: osu!'s kept as they were and its version kept, a same-named one gaining the new maps (each map's MD5 as it is now), the rest appended, osu!'s mirrored ones not written back, `collection.db.bak` the old file, a second export changing nothing, an unreadable file left alone, none yet made without a backup |
| `store` | The player's data in `taiko.db`: scores (in order, with and without pp), last plays, each map's offset, the maps whose skin is off and the favourites, written, closed, opened again and read back the same; written whole, what was left out is gone; replays found by name when the data folder moves. Bringing the old text files in: a realistic set (lines from before pp and mods, garbage, a last line cut short) read back as the game read them, the files untouched; a second launch doesn't bring them in again; a file that can't be read stops it and keeps nothing until it's mended; no files, an empty database; offsets from before osu!'s sign turned round. A launch: the first after the update brings the files in and the next reads the database; one that can't bring them in keeps to them and tries again; the database moves with the data folder. Each set's status on osu!: brought in from its file once, new answers kept, the file not read again |
| `pointer` | The song preview and the pointer: its autoplay box and seek graph take clicks, the wheel and the hand cursor, but only where nothing is drawn over them (the guide, the friends panel, the mod select, a drop-down or any other overlay) |
| `preview_reach` | The song preview's box on a `.tko` map: the lane's height on a plain map or one whose effects stay on the lane (a flash, a scroll change), taller by as far as the map moves or turns the playfield, worked out once when the map is picked |
| `clicks` | What every click does: on song select, settings, multiplayer, download, the editor home, the interface and playfield editors, the guide, the main menu, the music player, the friends overlay, medals, results and pause, each clickable area is clicked in its middle on a fresh client, and the scene it leads to, any message, quitting and the texts that appear or go are kept. Linux only |
| `song_menu` | The song list's right-click menu: the map's name once on top, then a row per action; what can be done to the difficulty or its whole set (Collect, Love, EPIC, Delete) is one row with a button for each, a lit button (loved, EPIC) takes it back, taiko.rs's actions are apart under their own heading, deleting comes last, and a song's own row offers only its set's. Every item takes clicks in one place; on a phone every button is tall enough for a thumb. Golden: `song-menu-difficulty`, `song-menu-song`, `song-menu-phone` |
| `map_delete` | Deleting maps in song select: Delete asks about the selected difficulty and Shift+Delete about its set, both from the right-click menu too; Cancel is picked at first and Esc cancels, nothing going; Delete sends a difficulty to the bin (a temporary folder in tests) with a note of where it came from, its set's other difficulties and folder staying, and a set or a set's last difficulty as its whole folder; the rows go at once and the library cache forgets them, so the next launch doesn't list them; a custom set's marker notes the deleted difficulty. A map deleted and then dropped in again as an archive is added back at once, not taken for one still in the list. The confirmation is golden (`map-delete-ask-difficulty`, `map-delete-ask-set`) |
| `menu_shift` | The way between the main menu and song select: Play moves the camera on, the menu going off to the left (taking no more clicks) and song select coming in from the right, song select having the keys at once; Esc runs it back, quicker, the menu having the keys at once and ending where it was; back halfway turns round from where it was with the menu that was left; another screen leaves no camera on its way; without animations both ways are a cut |
| `menu_aliasing` | Menu notes and bare icons share whole physical-pixel edges at native render densities without rounding text; centred and nested UI spaces preserve that grid and restore it afterwards; menu camera movement keeps the art aligned; art growing in small steps (a note on hover, an icon) grows a screen pixel or two at a time, never by a whole extra pixel per art pixel; the half-resolution text grid remains the fallback. The optional GPU suite also reproduces the old transparent seams and checks all eight menu icons against independent area coverage at five densities and two sizes |
| `ui_space` | A screen laid out in a space of its own (`Canvas::begin_space`, song select's 720 units): what it draws, clicks and clips lands where the same layout in the screen's 480 units would, the pointer is in its units meanwhile, text snaps to whole screen pixels of its units (not the screen's, nor the scale the wrong way round), a one-unit line stays a whole pixel or more from 720p up, and a space as tall as the screen changes nothing |
| `music_player` | The music player's own speed: `[` `]` move it 0.05x at a time and Shift five times as far, as in song select, within the game's range, the music playing at it, and the game's speed and keep-pitch in the settings left as they were; its keep-pitch switch, Daycore over the speed picked, `[` `]` going on from Daycore's speed, a click on the speed putting it back to 1x, and no DT, NC or HT buttons any more. With another window in front, the player's music stays as loud, and is quieter again once the player is closed |
| `custom_folder` | taiko.rs's own custom maps folder, apart from osu!'s Songs folder: listed beside the picked Songs folder, scanned alone when no Songs folder is found, its maps kept listed when a Songs folder is unplugged, and a lobby host may send a set from it. Its sets are known by their manifest offline: CUSTOM and EPIC without the website, never checked against the osu! set their files name, NOT SUBMITTED when never sent; the same set in osu!'s Songs folder is still checked against osu! |
| `custom_install` | Website custom sets installed and updated whole in taiko.rs's own folder: downloaded there (osu! sets still go to osu!'s Songs folder), the new version taking the old one's place with no chart of the older version left listed, a mapper's own difficulty going along, the folder keeping its name, a failed download changing nothing, the website's archive opened in the game going there too, and the version replaced put back from the song menu |
| `custom_routing` | What taiko.rs makes or is given goes into its own custom maps folder: a map made in the editor (and it opens there), a `.tko` set or our own `.rsz` opened in the game, and a lobby host's custom set; a plain osu! `.osz` and a host's osu! set still go into osu!'s Songs folder |
| `custom_migration` | Moving taiko.rs's maps out of osu!'s Songs folder into its own: offered once over song select for a website set and a `.tko` set, never osu!'s set, with nothing under the offer taking a click (golden `custom-move-ask`); Not now moves nothing and isn't asked again; Move takes the sets across whole, their last play and the editor's recent maps following them, and lists them from the new place without leaving song select; Settings > Library moves them at once, says when there's nothing to move, and moves them back |
| `moderation` | An admin's tools in the F9 panel against a scripted server that logs the game in as an admin and keeps what it sends: a player's button drawn before the overview changed acts on that player (not whoever took their row) and does nothing once they're gone, the selection leaving their row; a global chat line's delete button takes that line down after the lines above it changed; Ctrl+P on a player in the admin tab opens their profile. Every destructive action asks first (`/ban`, `/kick`, `/mute`, `/rmpfp`, `/purge`, `/delplay`, `/delboard`, `/closeroom`, `/roomkick`, the panel's kick, mute and close buttons, Love from the song menu), naming its player, play, lobby or map (`/delboard` alone: the selected map's title): Cancel is picked at first, so Enter right away and Esc both cancel, nothing behind the question takes a click, the wheel or a shortcut, and only the confirmed action reaches the server; `/unban` goes without asking. A mistyped `/command` in the global chat stays in the box with a hint, for an admin and a player alike, instead of going out as a message; `/help` shows every admin command, `/overview` included |

The client runs headless in these tests: no window, GPU or sound card. Charts are generated by
`maps.rs` and written to a temporary Songs folder. Frames are drawn at made-up instants, and
keys are pressed at the exact moment a note is due (`harness.rs`).

## Golden files

Most tests render what they check as text and compare it with a golden file in
`src/regression/snapshots/`. If the behaviour changes, the test fails with a diff and writes the
new text next to the old one as `<name>.snap.new` (ignored by git). CI uploads these files as an
artifact of the failed run.

- **The change is a bug**: fix the code until the test passes again.
- **The change is intended**: accept it with
  `TAIKO_BLESS=1 cargo test --locked --lib regression::`, review the diff of the `.snap` files,
  and commit them together with the code. Explain in the pull request why the golden output
  changed.

Never update golden files just to make CI pass without understanding the diff.

## Adding tests for a change

Every change to the client comes with regression tests for what it changes or adds:

- **New or changed gameplay** (judging, scoring, a mod, HP): add a chart to `maps.rs`, a player
  to `maps::Player` or a case to `gameplay.rs`. A new mod is picked up by `every_mod_on_its_own`
  and the mod table automatically, so bless and review its lines.
- **A new screen or a changed one**: add a shot in `screens.rs` and, if keys or clicks lead to
  it, a journey in `flows.rs`.
- **A change to how the playfield looks** (notes, lane, drum, judgements, a mod's look): add a
  frame or a mod to `drawing.rs`.
- **A change to a phone screen** (`mobile.rs`): add a shot in `phone.rs`.
- **A change to what the pointer reaches** (clicks, the wheel, the cursor): add a case to
  `pointer.rs`.
- **A new or changed message**: add it to the lists in `network.rs`. If old builds or servers
  send something different, add a case to `messages_from_older_servers_still_read`. Handle
  the message in a scripted-room test.
- **A new file format or setting**: add it to `formats.rs`. A new setting already shows in the
  `config.txt` golden files.
- **A bug fix**: add a test that fails without the fix.

Tests next to the code (`#[cfg(test)] mod tests`) are welcome too for details. The regression
suite is for behaviour seen from outside: what the player sees, what gets saved and what goes
over the network.

## Determinism

Golden files must never depend on time, the machine or the order tests run in:

- Use `harness::config()`, which turns off update checks, crash reports, Discord, sound and
  animations, points the online server at nothing and fixes the Random seed.
- Use `harness::ready` / `harness::settle` before reading a screen, so the client's background
  work (stars, BPM, pp, the preview) is finished. They draw frames in made-up time, and while
  anything in `State::busy` is on its way that time stands still, so a slow machine sees the
  same frames as a fast one. New background work goes into `State::busy` (or `State::is_due`
  when frames, not a thread, finish it); `harness::wait_idle` waits for it without moving time.
- `harness::state_with` pins the drawing switches that other tests running in parallel change
  (animations, accent, note colours).
- Round floats with `snapshot::num` (other systems' maths libraries differ in the last bits).
- Leave out texts that change by themselves with `screens::VOLATILE`.
- Tests never start other programs or reach the internet: `crate::offline` makes browsers,
  folder dialogs, osu!, ffmpeg, clipboard tools and restarts fail as if missing, and lets HTTP
  through only to this machine (the tests' fake servers). New code that spawns a program or
  asks a host goes through `offline::command`, `offline::internet()` or `offline::url()`.

Before committing new golden files, run the suite several times: a test that passes once and
fails the next time is a bug in the test.

## GPU font rendering

The regular suite needs no GPU. It checks text measurement, font selection and persistence,
missing-glyph fallback, and that canvas scaling and rotation leave atlas coordinates unchanged.

On a machine with a graphics adapter, also run:

```sh
cargo test --locked --features gpu-tests font_gpu -- --nocapture
```

This hardware check renders the production WGSL shader into an offscreen texture, using the
production font texture and upload code. It compares the pixels against independently sampled
CPU glyph bitmaps at screen scales 0.5, 1, 1.5, 2 and 3, combined with canvas scales 0.5, 1 and
1.5, and repeats after switching fonts. A second check renders large titles with native-density
glyphs at densities 1 through 4 and compares them with CPU rasters. A missing graphics adapter
is an error for this check.
Set `TAIKO_GPU_SHOTS` to an existing directory to save the GPU images for visual review.

The same command checks menu pixel art on the production shader. Its fixture first reproduces
the old seams with no art grid, then requires every fully covered interior pixel to have the
expected opaque colour after alignment. It covers all eight icons at densities 1, 1.5, 2.25, 3
and 4.5 and two note sizes. `TAIKO_GPU_SHOTS` also saves `menu-before.png` and `menu-after.png`.
