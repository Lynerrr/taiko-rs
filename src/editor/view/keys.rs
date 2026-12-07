//! The keyframe page of the Gimmicks panel and the track graph under the timeline: pick the
//! playfield or a group of notes, pick a property, and add, drag, ease and delete keys on its
//! track the way an animation track is edited in a video editor.

use super::{Btn, Drag, Keys, Mode, View, fmt_time, inside};
use crate::editor::keyframes::Subject;
use crate::hit::Canvas;
use crate::render::{accent, rgba};
use crate::tko::gimmick::{FieldProp, NoteProp, PropGroup};
use crate::tko::track::{Ease, Key};

const KEY: u32 = 0xFCB806;
const KEY_ON: u32 = 0xFFFFFF;

/// What the keyframe page can be told to do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum KAct {
    /// The playfield (`true`) or a group of notes.
    Target(bool),
    Group(i32),
    NewGroup,
    DeleteGroup,
    SelectGroup,
    Prop(usize),
    /// A group of playfield properties (Move, Look, Clones).
    Tab(usize),
    KeyHere,
    /// Opens the list of eases for the key picked (or for the next key placed).
    Ease,
    /// An ease from that list, by its index in `Ease::ALL`.
    SetEase(u8),
    DeleteKey,
    MakeTko,
}

/// How fast or backwards the scroll graph shows at most; faster keys sit at its edge.
const SCROLL_SHOWN: f64 = 8.0;

/// A number of the key picked, typed or stepped.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KF {
    /// The value of the key picked on the graph under the timeline.
    Value,
    /// Its time, in ms.
    Time,
    /// The value of the key picked on the Motion page's before-the-hit graph.
    BeforeValue,
    /// Its beats before the hit.
    BeforeBeats,
}

/// A round step for values over `span`: about a fortieth of it, as 1, 2 or 5 of a power of ten,
/// so a dragged key lands on 0.25 or 40, not 0.2371.
pub(super) fn nice_step(span: f64) -> f64 {
    let raw = (span.abs() / 40.0).max(1e-4);
    let p = 10f64.powf(raw.log10().floor());
    let m = raw / p;
    let n = if m <= 1.0 {
        1.0
    } else if m <= 2.0 {
        2.0
    } else if m <= 5.0 {
        5.0
    } else {
        10.0
    };
    n * p
}

/// `v` on the `step` grid, without float dust (0.30000000000000004).
pub(super) fn snap_value(v: f64, step: f64) -> f64 {
    ((v / step).round() * step * 1e6).round() / 1e6
}

/// A number as typed: no trailing zeros.
pub(super) fn trim_num(v: f64) -> String {
    let s = format!("{:.3}", (v * 1000.0).round() / 1000.0);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

impl View {
    /// The track being edited.
    pub(super) fn subject(&self) -> Subject {
        if self.scroll_mode() {
            Subject::Scroll
        } else if self.k_field {
            Subject::Field(FieldProp::ALL[self.k_prop.min(FieldProp::ALL.len() - 1)])
        } else {
            Subject::Group(
                self.k_group,
                NoteProp::ALL[self.k_prop.min(NoteProp::ALL.len() - 1)],
            )
        }
    }

    /// The keys picked on the graph, in track order: several, the one, or none.
    pub(super) fn picked_keys(&self) -> Vec<usize> {
        let n = self.ed.track_of(self.subject()).map_or(0, |t| t.keys.len());
        let Some(sel) = self.k_sel.filter(|&i| i < n) else {
            return Vec::new();
        };
        if self.k_many.contains(&sel) {
            let mut all: Vec<usize> = self.k_many.iter().copied().filter(|&i| i < n).collect();
            all.sort_unstable();
            all.dedup();
            all
        } else {
            vec![sel]
        }
    }

    /// Picks keys `at` (indices into the track), `main` the one the fields show.
    pub(super) fn pick_keys(&mut self, at: Vec<usize>, main: Option<usize>) {
        self.k_sel = main
            .filter(|m| at.contains(m))
            .or_else(|| at.last().copied());
        self.k_many = if at.len() > 1 { at } else { Vec::new() };
    }

    /// Whether the graph under the timeline is the keyframe graph.
    pub(super) fn keyframe_mode(&self) -> bool {
        self.mode == Mode::Effects && self.g_page == 2 && self.ed.is_tko() || self.scroll_mode()
    }

    /// Whether the graph under the timeline is the shared scroll's (the Motion page's Scroll
    /// tab).
    pub(super) fn scroll_mode(&self) -> bool {
        self.motion_mode() && self.m_tab == super::motion::SCROLL_TAB
    }

    fn group_count(&self) -> usize {
        self.ed.gimmick().map_or(0, |g| g.groups.len())
    }

    pub(super) fn draw_keys_page(&mut self, c: &mut Canvas, x: f32, mut y: f32, inner: f32) {
        let dim = rgba(0x9a9ab0, 1.0);
        let white = rgba(0xffffff, 1.0);
        if !self.ed.is_tko() {
            self.draw_tko_explainer(c, x, y, inner);
            return;
        }
        let groups = self.group_count();
        let mut items = vec![
            (
                tr!("Playfield").to_string(),
                Btn::K(KAct::Target(true)),
                self.k_field,
            ),
            (
                if groups == 0 {
                    tr!("Notes").to_string()
                } else {
                    tr!("Group {}/{}", self.k_group + 1, groups)
                },
                Btn::K(KAct::Target(false)),
                !self.k_field,
            ),
        ];
        if !self.k_field && groups > 0 {
            items.push(("<".to_string(), Btn::K(KAct::Group(-1)), false));
            items.push((">".to_string(), Btn::K(KAct::Group(1)), false));
            items.push((tr!("Select").to_string(), Btn::K(KAct::SelectGroup), false));
            items.push((tr!("Delete").to_string(), Btn::K(KAct::DeleteGroup), false));
        }
        items.push((
            tr!("+ Group from selection").to_string(),
            Btn::K(KAct::NewGroup),
            false,
        ));
        self.row(c, x, y, &items);
        y += 20.0;
        if !self.k_field && groups == 0 {
            c.text(
                x,
                y,
                6.5,
                dim,
                &Canvas::fit(
                    6.5,
                    inner,
                    tr!("Select notes on the timeline, then add them as a group to move them."),
                ),
            );
            return;
        }
        if self.k_field {
            let tabs: Vec<(String, Btn, bool)> = PropGroup::ALL
                .iter()
                .enumerate()
                .map(|(i, g)| (g.label().to_string(), Btn::K(KAct::Tab(i)), self.k_tab == i))
                .collect();
            self.row(c, x, y, &tabs);
            y += 19.0;
        }
        // (name, index into the property list, what it does)
        let names: Vec<(&str, usize, &str)> = if self.k_field {
            let tab = PropGroup::ALL[self.k_tab.min(PropGroup::ALL.len() - 1)];
            FieldProp::ALL
                .iter()
                .enumerate()
                .filter(|(_, p)| p.group() == tab)
                .map(|(i, p)| (p.name(), i, p.about()))
                .collect()
        } else {
            NoteProp::ALL
                .iter()
                .enumerate()
                .map(|(i, p)| (p.name(), i, p.about()))
                .collect()
        };
        let props: Vec<(String, Btn, bool)> = names
            .iter()
            .map(|(n, i, _)| (n.to_string(), Btn::K(KAct::Prop(*i)), self.k_prop == *i))
            .collect();
        let first = self.buttons.len();
        self.row(c, x, y, &props);
        for (k, (name, _, about)) in names.iter().enumerate() {
            let r = self.buttons[first + k].0;
            self.tips.push((r, format!("{name}\n{about}")));
        }
        y += 20.0;
        let s = self.subject();
        let now = self.ed.value_of(s, self.ed.time);
        let keys = self.ed.track_of(s).map_or(0, |t| t.keys.len());
        c.text(
            x,
            y,
            6.5,
            white,
            &Canvas::fit(
                6.5,
                inner,
                &tr!(
                    "{} at {}: {:.2}   {keys} keys",
                    s.name(),
                    fmt_time(self.ed.time),
                    now;
                    keys
                ),
            ),
        );
        y += 12.0;
        let key = self
            .k_sel
            .and_then(|i| self.ed.track_of(s).and_then(|t| t.keys.get(i)).copied());
        let ease = key.map_or(self.k_ease, |k| k.ease);
        let picked = self.picked_keys().len();
        let mut row = vec![
            (tr!("Key here").to_string(), Btn::K(KAct::KeyHere), false),
            (
                tr!("Ease: {}", ease.label()),
                Btn::K(KAct::Ease),
                self.fx_drop
                    .is_some_and(|d| d.0 == super::clips::KEY_EASE_DROP),
            ),
        ];
        if key.is_some() {
            let label = if picked > 1 {
                tr!("Delete {picked} keys"; picked)
            } else {
                tr!("Delete key").to_string()
            };
            row.push((label, Btn::K(KAct::DeleteKey), false));
        }
        let end = self.row(c, x, y, &row);
        // The picked key's value and time: click one to type it, - and + step it.
        if let Some(k) = key {
            let w = ((x + inner - end) / 2.0 - 3.0).max(60.0);
            self.key_number(c, [end, y, w], KF::Value, tr!("Value"), trim_num(k.v));
            self.key_number(
                c,
                [end + w + 4.0, y, w],
                KF::Time,
                tr!("At ms"),
                format!("{}", k.t.round()),
            );
        }
        y += 20.0;
        let hint = match key {
            Some(_) if picked > 1 => tr!(
                "{picked} keys picked: drag one to move them all (Ctrl+drag copies)   Ctrl+C / Ctrl+V copy and paste at the playhead   Delete removes them   a value typed goes on all of them";
                picked
            ),
            Some(k) => tr!(
                "key at {}: {}   click a number to type it   drag snaps to {}, Shift: free   Shift / Ctrl+click picks more, drag on empty space boxes them   Ctrl+C / Ctrl+V: copy keys",
                fmt_time(k.t),
                trim_num(k.v),
                trim_num(nice_step(self.key_range().1 - self.key_range().0))
            ),
            None => tr!(
                "click the graph below to add a key, drag a box to pick several, drag a key to move it, right-click to delete   Ctrl+C / Ctrl+V: copy all keys"
            )
            .into(),
        };
        c.text(x, y, 6.0, dim, &Canvas::fit(6.0, inner, &hint));
    }

    /// A typed number of the key picked: label and value (click to type), then - and +.
    pub(super) fn key_number(
        &mut self,
        c: &mut Canvas,
        [x, y, w]: [f32; 3],
        f: KF,
        label: &str,
        value: String,
    ) {
        let field = super::Field::Key(f);
        let typing = matches!(&self.typing, Some((tf, _)) if *tf == field);
        let text = match &self.typing {
            Some((tf, t)) if *tf == field => format!("{label}: {t}_"),
            _ => format!("{label} {value}"),
        };
        let lw = (w - 32.0).max(20.0);
        self.button(c, [x, y, lw, 16.0], &text, Btn::Edit(field), typing);
        self.button(
            c,
            [x + lw + 2.0, y, 14.0, 16.0],
            "-",
            Btn::Dec(field),
            false,
        );
        self.button(
            c,
            [x + lw + 17.0, y, 14.0, 16.0],
            "+",
            Btn::Inc(field),
            false,
        );
    }

    /// The key picked (on the graph under the timeline, or the Motion page's) gets `v` for its
    /// number `f`.
    pub(super) fn key_typed(&mut self, f: KF, v: f64) {
        if !v.is_finite() {
            self.status = tr!("not a number").into();
            return;
        }
        match f {
            KF::Value | KF::Time => {
                let s = self.subject();
                let Some(i) = self.k_sel else { return };
                let Some(k) = self.ed.track_of(s).and_then(|t| t.keys.get(i)).copied() else {
                    return;
                };
                let picked = self.picked_keys();
                if picked.len() > 1 {
                    // A value typed goes on every key picked; a time moves them all with
                    // the one shown.
                    let base = self
                        .ed
                        .track_of(s)
                        .map(|t| t.keys.clone())
                        .unwrap_or_default();
                    let main = picked.iter().position(|&p| p == i);
                    let at = if f == KF::Value {
                        if !self.ed.edit_keys(s, &picked, |key| Key { v, ..key }) {
                            return;
                        }
                        self.ed.key_indices(
                            s,
                            &picked
                                .iter()
                                .filter_map(|&p| base.get(p))
                                .copied()
                                .collect::<Vec<_>>(),
                        )
                    } else {
                        self.ed
                            .shift_keys(s, &base, &picked, v.max(0.0) - k.t, 0.0, false, false)
                    };
                    let main = main.and_then(|m| at.get(m).copied());
                    self.pick_keys(at, main);
                    self.mark_stale();
                    return;
                }
                let key = if f == KF::Value {
                    Key { v, ..k }
                } else {
                    Key { t: v.max(0.0), ..k }
                };
                if self.ed.move_key(s, i, key, false) {
                    self.k_sel = self.ed.track_of(s).and_then(|tr| tr.near(key.t, 0.0));
                    self.k_many.clear();
                    self.mark_stale();
                }
            }
            KF::BeforeValue | KF::BeforeBeats => self.before_key_set(f, v),
        }
    }

    /// Steps number `f` of the key picked a notch (Shift: ten, Alt: a tenth).
    pub(super) fn key_step(&mut self, f: KF, dir: f64, keys: super::Keys) {
        let k = if keys.shift {
            10.0
        } else if keys.alt {
            0.1
        } else {
            1.0
        };
        match f {
            KF::Value | KF::Time => {
                let s = self.subject();
                let Some(key) = self
                    .k_sel
                    .and_then(|i| self.ed.track_of(s).and_then(|t| t.keys.get(i)).copied())
                else {
                    return;
                };
                let picked = self.picked_keys();
                if f == KF::Value && picked.len() > 1 {
                    // Every key picked goes up or down by the step, each from its own value.
                    let (lo, hi) = self.key_range();
                    let dv = dir * nice_step(hi - lo) * k;
                    let base = self
                        .ed
                        .track_of(s)
                        .map(|t| t.keys.clone())
                        .unwrap_or_default();
                    let main = picked.iter().position(|&p| Some(p) == self.k_sel);
                    let at = self.ed.shift_keys(s, &base, &picked, 0.0, dv, false, false);
                    let main = main.and_then(|m| at.get(m).copied());
                    self.pick_keys(at, main);
                    self.mark_stale();
                    return;
                }
                let v = if f == KF::Value {
                    let (lo, hi) = self.key_range();
                    let step = nice_step(hi - lo) * k;
                    snap_value(key.v + dir * step, step.min(nice_step(hi - lo)))
                } else {
                    // A snap step of the editor's grid; Shift a beat's worth of them.
                    let mut t = key.t;
                    let n = if keys.shift { 4 } else { 1 };
                    for _ in 0..n {
                        t = crate::editor::timing::step(
                            &self.ed.chart.timing,
                            t,
                            dir > 0.0,
                            self.ed.snap,
                        );
                    }
                    t
                };
                self.key_typed(f, v);
            }
            KF::BeforeValue | KF::BeforeBeats => self.before_key_step(f, dir * k),
        }
    }

    /// Ctrl+C on the key graph: the keys picked, or with none every key of the track. False
    /// when there is nothing to copy (so notes are copied instead).
    pub(super) fn copy_keys(&mut self) -> bool {
        let s = self.subject();
        let picked = self.picked_keys();
        let Some(tr) = self.ed.track_of(s) else {
            return false;
        };
        let keys: Vec<Key> = if picked.is_empty() {
            tr.keys.clone()
        } else {
            picked
                .iter()
                .filter_map(|&i| tr.keys.get(i))
                .copied()
                .collect()
        };
        if keys.is_empty() {
            return false;
        }
        let n = keys.len();
        self.k_copied = Some(keys);
        self.status = if n == 1 {
            tr!("1 key copied: Ctrl+V lays it at the playhead (on any property)").into()
        } else {
            tr!("{n} keys copied: Ctrl+V lays them at the playhead (on any property)"; n)
        };
        true
    }

    /// Ctrl+V on the key graph: the keys copied, the first at the playhead, the rest as far
    /// apart as they were. The playhead goes past them, so pasting again lays the next copy.
    pub(super) fn paste_keys(&mut self) {
        let Some(keys) = self.k_copied.clone() else {
            return;
        };
        let s = self.subject();
        let at = self.ed.snapped(self.ed.time.max(0.0));
        if self.ed.paste_keys(s, &keys, at) {
            let first = keys.first().map_or(0.0, |k| k.t);
            let last = keys.last().map_or(0.0, |k| k.t);
            // The keys laid are picked, to drag them on from there.
            let laid: Vec<Key> = keys
                .iter()
                .map(|k| Key {
                    t: at + (k.t - first),
                    ..*k
                })
                .collect();
            let picked = self.ed.key_indices(s, &laid);
            let main = self.ed.track_of(s).and_then(|tr| tr.near(at, 0.0));
            self.pick_keys(picked, main);
            if keys.len() > 1 {
                self.set_time(at + (last - first));
            }
            let n = keys.len();
            self.status = if n == 1 {
                tr!("pasted 1 key").into()
            } else {
                tr!("pasted {n} keys"; n)
            };
            self.mark_stale();
        }
    }

    pub(super) fn press_key_action(&mut self, a: KAct) {
        match a {
            KAct::Target(field) => {
                self.k_field = field;
                self.k_prop = 0;
                self.k_tab = 0;
                self.k_sel = None;
            }
            KAct::Group(d) => {
                let n = self.group_count() as i32;
                if n > 0 {
                    self.k_group = (self.k_group as i32 + d).rem_euclid(n) as usize;
                    self.k_sel = None;
                }
            }
            KAct::NewGroup => match self.ed.add_group_from_selection() {
                Ok(i) => {
                    self.k_field = false;
                    self.k_group = i;
                    self.k_prop = 0;
                    self.k_tab = 0;
                    self.k_sel = None;
                    self.status = tr!("group {} made", i + 1);
                }
                Err(e) => self.status = e,
            },
            KAct::DeleteGroup => {
                if self.ed.delete_group(self.k_group) {
                    self.k_group = self.k_group.saturating_sub(1);
                    self.k_sel = None;
                    self.mark_stale();
                }
            }
            KAct::SelectGroup => self.ed.select_group(self.k_group),
            KAct::Prop(i) => {
                self.k_prop = i;
                self.k_sel = None;
            }
            KAct::Tab(i) => {
                self.k_tab = i.min(PropGroup::ALL.len() - 1);
                // The first property of the group, so the graph below is one of its own.
                if let Some(at) = FieldProp::ALL
                    .iter()
                    .position(|p| p.group() == PropGroup::ALL[self.k_tab])
                {
                    self.k_prop = at;
                }
                self.k_sel = None;
            }
            KAct::KeyHere => {
                let (s, t) = (self.subject(), self.ed.time);
                if self.ed.key_here(s, t, self.k_ease) {
                    self.k_many.clear();
                    self.k_sel = self.ed.track_of(s).and_then(|tr| tr.near(t, 0.0));
                    self.mark_stale();
                }
            }
            KAct::Ease => {
                let at = self
                    .buttons
                    .iter()
                    .rev()
                    .find(|(_, b)| *b == Btn::K(KAct::Ease))
                    .map(|(r, _)| *r);
                self.fx_drop = at.map(|r| (super::clips::KEY_EASE_DROP, r));
            }
            KAct::SetEase(i) => {
                let Some(ease) = Ease::ALL.get(i as usize).copied() else {
                    return;
                };
                self.k_ease = ease;
                let s = self.subject();
                let picked = self.picked_keys();
                if !picked.is_empty() && self.ed.edit_keys(s, &picked, |k| Key { ease, ..k }) {
                    self.mark_stale();
                }
            }
            KAct::DeleteKey => {
                let s = self.subject();
                let picked = self.picked_keys();
                self.pick_keys(Vec::new(), None);
                if !picked.is_empty() && self.ed.remove_keys(s, &picked) {
                    if picked.len() > 1 {
                        self.status = tr!("deleted {} keys", picked.len());
                    }
                    self.mark_stale();
                }
            }
            // In a session, the difficulty becomes a .tko for everyone (a copy of our own would
            // be taken back by the session's next edit).
            KAct::MakeTko if self.collab.is_some() => match self.ed.make_tko_shared() {
                Ok(p) => {
                    let file = p
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    self.status = tr!(
                        "this difficulty is a .tko for everyone in the session now; it's saved as {file}, the .osu stays as it was";
                        file
                    );
                    if self.g_page != 4 {
                        self.g_page = 2;
                    }
                    self.mark_stale();
                }
                Err(e) => self.status = e,
            },
            KAct::MakeTko => match self.ed.make_tko() {
                Ok(p) => {
                    self.status = tr!("made {}", p.display());
                    // The page it was made from (clips or keyframes) goes on.
                    if self.g_page != 4 {
                        self.g_page = 2;
                    }
                    self.mark_stale();
                }
                Err(e) => self.status = e,
            },
        }
    }

    // ---- the graph ----

    /// The values the graph shows: the keys' own range, with room, and never a hair-thin span.
    pub(super) fn key_range(&self) -> (f64, f64) {
        if let Some(r) = self.k_frozen {
            return r;
        }
        let s = self.subject();
        let (mut lo, mut hi) = (s.default_value(), s.default_value());
        if s == Subject::Scroll {
            // Stopped and as mapped always show; a jump's huge speed for a millisecond would
            // flatten everything else, so the graph stops short of it.
            lo = 0.0;
        }
        if let Some(t) = self.ed.track_of(s) {
            for k in &t.keys {
                let v = if s == Subject::Scroll {
                    k.v.clamp(-SCROLL_SHOWN, SCROLL_SHOWN)
                } else {
                    k.v
                };
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
        let span = (hi - lo).max(s.min_span());
        let mid = (hi + lo) / 2.0;
        let (lo, hi) = (mid - span * 0.6, mid + span * 0.6);
        let (rlo, rhi) = s.range();
        (lo.max(rlo.min(lo)), hi.min(rhi.max(hi)))
    }

    pub(super) fn key_y(&self, v: f64, r: (f64, f64)) -> f32 {
        let [_, y, _, h] = self.layout.graph;
        let f = ((v - r.0) / (r.1 - r.0).max(1e-9)).clamp(-0.05, 1.05);
        y + h - 6.0 - f as f32 * (h - 12.0)
    }

    fn y_key(&self, py: f32, r: (f64, f64)) -> f64 {
        let [_, y, _, h] = self.layout.graph;
        r.0 + ((y + h - 6.0 - py) / (h - 12.0)) as f64 * (r.1 - r.0)
    }

    pub(super) fn draw_key_graph(&mut self, c: &mut Canvas) {
        let [x, y, w, h] = self.layout.graph;
        c.round_rect(
            [x, y],
            [w, h],
            3.0,
            rgba(0x101016, 0.95),
            rgba(0x2a2a38, 1.0),
            1.0,
        );
        let start = c.shapes.len();
        let s = self.subject();
        let r = self.key_range();
        for v in [s.default_value(), r.0, r.1] {
            let ly = self.key_y(v, r);
            c.rect(
                x + 1.0,
                ly,
                w - 2.0,
                1.0,
                rgba(0xffffff, if v == s.default_value() { 0.22 } else { 0.07 }),
            );
            c.text(
                x + 3.0,
                ly - 8.0,
                6.0,
                rgba(0x6a6a80, 1.0),
                &format!("{v:.1}"),
            );
        }
        // The track as the game evaluates it.
        let mut px = x;
        while px < x + w {
            let v = self.ed.value_of(s, self.t_at(px));
            c.rect(px, self.key_y(v, r) - 0.5, 2.0, 1.5, rgba(KEY, 0.9));
            px += 2.0;
        }
        let picked = self.picked_keys();
        if let Some(t) = self.ed.track_of(s) {
            for (i, k) in t.keys.iter().enumerate() {
                let kx = self.x_of(k.t);
                if kx < x - 6.0 || kx > x + w + 6.0 {
                    continue;
                }
                let on = picked.contains(&i);
                c.circle(
                    kx,
                    self.key_y(k.v, r),
                    if on { 5.0 } else { 4.0 },
                    rgba(if on { KEY_ON } else { KEY }, 1.0),
                    rgba(0x000000, 0.8),
                    1.0,
                );
            }
        }
        // A box picking keys.
        if let Drag::KBox { t0, y0, t1, y1, .. } = self.drag {
            let (a, b) = (self.x_of(t0.min(t1)), self.x_of(t0.max(t1)));
            let (top, bottom) = (y0.min(y1), y0.max(y1));
            c.rect(a, top, b - a, bottom - top, rgba(accent(), 0.12));
            for (rx, ry, rw, rh) in [
                (a, top, b - a, 1.0),
                (a, bottom - 1.0, b - a, 1.0),
                (a, top, 1.0, bottom - top),
                (b - 1.0, top, 1.0, bottom - top),
            ] {
                c.rect(rx, ry, rw, rh, rgba(accent(), 0.8));
            }
        }
        let px = self.x_of(self.ed.time);
        c.rect(px - 0.75, y + 1.0, 1.5, h - 2.0, rgba(0xffffff, 0.8));
        c.clip_since(start, x, y, w, h);
        let hint = tr!(
            "{}: click add   drag move   drag on empty: box   Shift/Ctrl+click: pick more   right-click delete",
            s.name()
        );
        c.text(
            x + w - 4.0 - Canvas::text_width(6.0, &hint),
            y + 3.0,
            6.0,
            rgba(0x6a6a80, 1.0),
            &hint,
        );
    }

    fn key_near(&self, x: f32, y: f32) -> Option<usize> {
        let s = self.subject();
        let r = self.key_range();
        self.ed
            .track_of(s)?
            .keys
            .iter()
            .enumerate()
            .filter(|(_, k)| {
                (self.x_of(k.t) - x).abs() <= 7.0 && (self.key_y(k.v, r) - y).abs() <= 8.0
            })
            .min_by(|a, b| {
                (self.x_of(a.1.t) - x)
                    .abs()
                    .total_cmp(&(self.x_of(b.1.t) - x).abs())
            })
            .map(|(i, _)| i)
    }

    /// A value read off the graph showing range `r`: on a round step of it, or to the
    /// hundredth with Shift held.
    fn graph_snap(&self, v: f64, r: (f64, f64)) -> f64 {
        if self.held.shift {
            (v * 100.0).round() / 100.0
        } else {
            snap_value(v, nice_step(r.1 - r.0))
        }
    }

    /// A press on the key graph. On a key: Shift or Ctrl+click takes it in or out of the keys
    /// picked, a drag moves the keys picked together (Ctrl: copies of them). On empty space: a
    /// click lays a key there, a drag boxes keys to pick (Shift or Ctrl: added to the others).
    pub(super) fn key_graph_down(&mut self, x: f32, y: f32, keys: Keys) {
        self.k_frozen = Some(self.key_range());
        self.k_click = None;
        let add = keys.shift || keys.ctrl;
        let Some(i) = self.key_near(x, y) else {
            let t = self.t_at(x);
            self.drag = Drag::KBox {
                t0: t,
                y0: y,
                t1: t,
                y1: y,
                add,
            };
            return;
        };
        let mut group = self.picked_keys();
        if keys.ctrl {
            // Ctrl, as on the clips: a drag drags copies of the keys picked (of this one alone
            // when it isn't one of them); a click takes it in or out.
            if !group.contains(&i) {
                group = vec![i];
            }
            self.k_click = Some(i);
            self.start_key_drag(i, group, true, (x, y));
            return;
        }
        if keys.shift {
            if let Some(k) = group.iter().position(|&g| g == i) {
                group.remove(k);
                let main = group.last().copied();
                self.pick_keys(group, main);
                self.k_frozen = None;
                return;
            }
            group.push(i);
            group.sort_unstable();
            self.pick_keys(group.clone(), Some(i));
        } else if group.len() > 1 && group.contains(&i) {
            // One of several picked: they move together, and a click picks it alone.
            self.k_sel = Some(i);
            self.k_click = Some(i);
        } else {
            group = vec![i];
            self.pick_keys(group.clone(), Some(i));
        }
        self.start_key_drag(i, group, false, (x, y));
    }

    /// A drag of keys `group` by key `index` begins: the track as it is now is what each step
    /// of it is laid out from.
    fn start_key_drag(&mut self, index: usize, group: Vec<usize>, copy: bool, down: (f32, f32)) {
        let s = self.subject();
        self.k_base = self
            .ed
            .track_of(s)
            .map(|t| t.keys.clone())
            .unwrap_or_default();
        self.k_base_picked = group;
        self.drag = Drag::Key {
            index,
            copy,
            down,
            moved: false,
        };
    }

    pub(super) fn key_graph_drag(&mut self, x: f32, y: f32) {
        match self.drag {
            Drag::KBox { t0, y0, add, .. } => {
                self.drag = Drag::KBox {
                    t0,
                    y0,
                    t1: self.t_at(x),
                    y1: y,
                    add,
                };
            }
            Drag::Key {
                index,
                copy,
                down,
                moved,
            } => {
                if !moved && (x - down.0).abs() < 3.0 && (y - down.1).abs() < 3.0 {
                    return;
                }
                self.drag = Drag::Key {
                    index,
                    copy,
                    down,
                    moved: true,
                };
                self.k_click = None;
                let s = self.subject();
                let r = self.k_frozen.unwrap_or_else(|| self.key_range());
                let Some(grabbed) = self.k_base.get(index).copied() else {
                    return;
                };
                let t = self.ed.snapped(self.t_at(x)).max(0.0);
                let v = self.graph_snap(self.y_key(y, r), r);
                let base = std::mem::take(&mut self.k_base);
                let group = self.k_base_picked.clone();
                let at =
                    self.ed
                        .shift_keys(s, &base, &group, t - grabbed.t, v - grabbed.v, copy, true);
                self.k_base = base;
                let main = group
                    .iter()
                    .position(|&g| g == index)
                    .and_then(|m| at.get(m).copied());
                self.pick_keys(at, main);
                self.mark_stale();
            }
            _ => {}
        }
    }

    pub(super) fn key_graph_up(&mut self, drag: Drag) {
        self.k_frozen = None;
        match drag {
            Drag::Key {
                index, copy, moved, ..
            } => {
                self.k_base.clear();
                self.k_base_picked.clear();
                if moved {
                    self.ed.end_drag();
                    self.mark_stale();
                    if copy {
                        let n = self.picked_keys().len();
                        self.status = if n == 1 {
                            tr!("copied 1 key").into()
                        } else {
                            tr!("copied {n} keys"; n)
                        };
                    }
                    return;
                }
                if self.k_click.take() != Some(index) {
                    return;
                }
                let mut group = self.picked_keys();
                if copy {
                    // Ctrl and a click: in or out of the keys picked.
                    if let Some(k) = group.iter().position(|&g| g == index) {
                        group.remove(k);
                        let main = group.last().copied();
                        self.pick_keys(group, main);
                    } else {
                        group.push(index);
                        group.sort_unstable();
                        self.pick_keys(group, Some(index));
                    }
                } else {
                    self.pick_keys(vec![index], Some(index));
                }
            }
            Drag::KBox {
                t0,
                y0,
                t1,
                y1,
                add,
            } => {
                let click = (self.x_of(t1) - self.x_of(t0)).abs() < 3.0 && (y1 - y0).abs() < 3.0;
                if click {
                    if !add {
                        self.key_at_point(self.x_of(t0), y0);
                    }
                    return;
                }
                let s = self.subject();
                let r = self.key_range();
                let (a, b) = (t0.min(t1), t0.max(t1));
                let (top, bottom) = (y0.min(y1), y0.max(y1));
                let hit: Vec<usize> = self.ed.track_of(s).map_or(Vec::new(), |tr| {
                    tr.keys
                        .iter()
                        .enumerate()
                        .filter(|(_, k)| {
                            let ky = self.key_y(k.v, r);
                            k.t >= a && k.t <= b && ky >= top - 3.0 && ky <= bottom + 3.0
                        })
                        .map(|(i, _)| i)
                        .collect()
                });
                let mut at = if add { self.picked_keys() } else { Vec::new() };
                for i in hit {
                    if !at.contains(&i) {
                        at.push(i);
                    }
                }
                at.sort_unstable();
                let main = self.k_sel.filter(|m| add && at.contains(m));
                let n = at.len();
                self.pick_keys(at, main);
                if n > 1 {
                    self.status = tr!("{n} keys picked"; n);
                }
            }
            _ => {}
        }
    }

    /// A key laid where the graph was clicked, picked alone.
    fn key_at_point(&mut self, x: f32, y: f32) {
        let s = self.subject();
        let r = self.key_range();
        let t = self.ed.snapped(self.t_at(x)).max(0.0);
        let v = self.graph_snap(self.y_key(y, r), r);
        if self.ed.key(
            s,
            Key {
                t,
                v,
                ease: self.k_ease,
            },
            false,
        ) {
            let at = self.ed.track_of(s).and_then(|tr| tr.near(t, 0.0));
            self.pick_keys(at.into_iter().collect(), at);
            self.mark_stale();
        }
    }

    pub(super) fn key_graph_right(&mut self, x: f32, y: f32) -> bool {
        if !inside(self.layout.graph, x, y) {
            return false;
        }
        if let Some(i) = self.key_near(x, y) {
            let s = self.subject();
            if self.ed.remove_key(s, i) {
                self.pick_keys(Vec::new(), None);
                self.mark_stale();
            }
        }
        true
    }
}
