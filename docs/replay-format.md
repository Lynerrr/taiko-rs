# Replay format

A replay is one JSON object (`taiko_logic::scores::Replay`), written as a `.json` file next to
the score index and sent with each online play (`online::ScoreSubmit`).

`version` names the judging and scoring rules the play was made under (`REPLAY_VERSION`). It
changes only when the rules do: new fields are optional, so older games still read newer files.

## Presses

`inputs` holds `[map time ms, key]` for each drum press, in order. Keys: 0 left rim, 1 left
centre, 2 right centre, 3 right rim. Map time is the chart's time with the offset applied, so
playing `inputs` back on the same chart with the same rules gives the same play.

## Timeline

`timeline` (absent in older replays and in plays that weren't recorded) holds the play in real
time. Playback never reads it.

| Field | Meaning |
| --- | --- |
| `releases` | `[map time ms, key]` for each drum key let go, keys as in `inputs`. Touch columns have no releases. |
| `clock` | `[monotonic ms, map time ms]` pairs: one every 250 ms of play (the first frame at least 250 ms after the last pair), one when a pause begins, one just before an intro skip and one on the first frame after it or after a pause. |
| `pauses` | `[monotonic ms paused, monotonic ms resumed]` per pause; the resume countdown counts as paused. |
| `devices` | What the drum was played with, first use first: `keyboard`, `touch`. |

Monotonic ms are counted from when recording began (the play's start), read from Rust's
`Instant` and rounded to the microsecond. They never come from the system clock, so a clock
change during a play doesn't show in them.

Plays sent online leave the timeline out when the line would come near the server's limit with
it (`ScoreSubmit::fit`); the replay file still keeps it.
