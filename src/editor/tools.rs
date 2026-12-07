//! The gimmick tools as the editor runs them: pick a structure, aim it at the playhead or at the
//! selected notes, and it lands as one undo step.
//!
//! The builders in `gimmicks` and `sv_curves` do the arithmetic; this is where they meet the chart:
//! the base timing snapshot they read, the kiai and volume carried onto what they write, the SV
//! lines a wall replaces, and the checks before anything is committed.

use super::chart::{Chart, HitObject, Taiko, TimingPoint};
use super::gimmicks::{self, FakeKind, GimmickConfig, NoteKind};
use super::history::Command;
use super::state::Editor;
use super::sv_curves::{SvModel, SvSource};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GimmickTool {
    BarlineNote,
    FakeSlider,
    FakeBig,
    Shiny,
    FakeNote,
    RedLine,
    AntiBarline,
    HiddenAnti,
}

impl GimmickTool {
    pub const ALL: [GimmickTool; 8] = [
        GimmickTool::BarlineNote,
        GimmickTool::FakeSlider,
        GimmickTool::FakeBig,
        GimmickTool::Shiny,
        GimmickTool::FakeNote,
        GimmickTool::RedLine,
        GimmickTool::AntiBarline,
        GimmickTool::HiddenAnti,
    ];

    pub fn label(self) -> &'static str {
        match self {
            GimmickTool::BarlineNote => tr!("Barline note"),
            GimmickTool::FakeSlider => tr!("Fake slider"),
            GimmickTool::FakeBig => tr!("Big fake"),
            GimmickTool::Shiny => tr!("Shiny"),
            GimmickTool::FakeNote => tr!("Hidden note"),
            GimmickTool::RedLine => tr!("Red line"),
            GimmickTool::AntiBarline => tr!("Anti-barline"),
            GimmickTool::HiddenAnti => tr!("Hidden anti"),
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            GimmickTool::BarlineNote => {
                tr!("a note drawn out of barlines (don: one bar, kat: three)")
            }
            GimmickTool::FakeSlider => tr!("a slider of negative length: draws, can't be hit"),
            GimmickTool::FakeBig => tr!("the same, as the big (finisher) body"),
            GimmickTool::Shiny => tr!("a white glow of fake sliders beside a note that stays"),
            GimmickTool::FakeNote => {
                tr!("hides the note and leaves only a fake slider (kat: big)")
            }
            GimmickTool::RedLine => tr!("one red line: a standalone speed change"),
            GimmickTool::AntiBarline => tr!("a solid wall of bars with each note a slit in it"),
            GimmickTool::HiddenAnti => {
                tr!("the same wall drawn by osu!: four lines per note")
            }
        }
    }

    /// Builds from a range of notes rather than at single times.
    pub fn is_wall(self) -> bool {
        matches!(self, GimmickTool::AntiBarline | GimmickTool::HiddenAnti)
    }
}

/// Where a tool lands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    /// At the playhead, a don.
    Playhead(bool),
    /// On each selected note (a wall: on the selection's range, or the whole chart).
    Selection,
}

/// What a tool would write.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub remove: Vec<TimingPoint>,
    pub timing: Vec<TimingPoint>,
    pub objects: Vec<HitObject>,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.timing.is_empty() && self.objects.is_empty()
    }

    pub fn summary(&self) -> String {
        let (r, n) = (self.timing.len(), self.objects.len());
        if self.remove.is_empty() {
            tr!("{r} lines, {n} objects"; r, n)
        } else {
            let gone = self.remove.len();
            tr!("{r} lines, {n} objects, {gone} SV lines replaced"; r, n, gone)
        }
    }
}

impl Editor {
    /// The timing the tools read: the snapshot, taken from the chart at first use.
    pub fn base_timing(&mut self) -> Vec<TimingPoint> {
        if self.base.is_none() {
            self.base = Some(self.chart.timing.clone());
        }
        self.base.clone().unwrap_or_default()
    }

    /// Takes the chart as it is now as the base (the mapper says this is the clean timing).
    pub fn reset_base(&mut self) {
        self.base = Some(self.chart.timing.clone());
    }

    pub fn base_looks_gimmicked(&self) -> bool {
        gimmicks::looks_gimmicked(self.base.as_deref().unwrap_or(&self.chart.timing))
    }

    fn notes_for(&self, target: Target) -> Vec<HitObject> {
        match target {
            Target::Selection => self.selected(),
            Target::Playhead(_) => Vec::new(),
        }
    }

    /// What `tool` would write at `target`, without touching the chart.
    pub fn plan_gimmick(&mut self, tool: GimmickTool, target: Target) -> Result<Plan, String> {
        let cfg: GimmickConfig = self.gimmick.clone();
        cfg.validate()?;
        let base = self.base_timing();
        let mut plan = Plan::default();

        if tool.is_wall() {
            let mut notes = self.notes_for(target);
            if notes.is_empty() {
                notes = self.chart.objects.clone();
            }
            // Fakes are never hit, so a wall needs no slit for them.
            notes.retain(|o| o.is_circle() && !o.fake);
            if notes.is_empty() {
                return Err(tr!("no notes to build a wall around").into());
            }
            let first = notes.iter().map(|o| o.time).fold(f64::INFINITY, f64::min);
            let last = notes
                .iter()
                .map(|o| o.time)
                .fold(f64::NEG_INFINITY, f64::max);
            plan.timing = if tool == GimmickTool::AntiBarline {
                let times: Vec<f64> = self.chart.objects.iter().map(|o| o.time).collect();
                let model = self
                    .sv_curves
                    .then(|| SvModel::build(&base, &times, first, last, true));
                gimmicks::anti_barline(
                    &notes,
                    first,
                    last,
                    &base,
                    &cfg,
                    model.as_ref().map(|m| m as &dyn SvSource),
                )
            } else {
                gimmicks::hidden_anti_barline(&notes, first, last, &base, &cfg)
            };
            // The wall writes the chart's SV itself, so the lines it covers are replaced.
            if let (Some(a), Some(b)) = (
                plan.timing.iter().map(|p| p.time).reduce(f64::min),
                plan.timing.iter().map(|p| p.time).reduce(f64::max),
            ) {
                plan.remove = self
                    .chart
                    .timing
                    .iter()
                    .filter(|p| !p.is_red() && p.time >= a && p.time <= b)
                    .cloned()
                    .collect();
            }
        } else {
            // One structure per time: the playhead's, or each selected plain note's.
            let spots: Vec<(i64, bool, f64, f64)> = match target {
                Target::Playhead(kat) => {
                    vec![(self.snapped(self.time) as i64, kat, 256.0, 192.0)]
                }
                Target::Selection => self
                    .selected()
                    .iter()
                    .filter(|o| o.is_circle())
                    .map(|o| (o.time as i64, o.taiko() == Taiko::Kat, o.x, o.y))
                    .collect(),
            };
            if spots.is_empty() {
                return Err(tr!("select a don or kat first").into());
            }
            let on_notes = target == Target::Selection;
            for (t, kat, x, y) in spots {
                let mut built = match tool {
                    GimmickTool::BarlineNote => {
                        let mut c = cfg.clone();
                        // On an existing note the note is already there.
                        c.place_notes = c.place_notes && !on_notes;
                        gimmicks::barline_note(
                            t,
                            &base,
                            &c,
                            if kat { NoteKind::Kat } else { NoteKind::Don },
                        )
                    }
                    GimmickTool::FakeSlider | GimmickTool::FakeBig => gimmicks::fake_slider(
                        t,
                        &base,
                        &cfg,
                        FakeKind::Regular,
                        x,
                        y,
                        false,
                        None,
                        tool == GimmickTool::FakeBig,
                    ),
                    GimmickTool::Shiny => gimmicks::fake_slider(
                        t,
                        &base,
                        &cfg,
                        if kat { FakeKind::Kat } else { FakeKind::Don },
                        x,
                        y,
                        true,
                        None,
                        false,
                    ),
                    GimmickTool::FakeNote => gimmicks::fake_slider(
                        t,
                        &base,
                        &cfg,
                        if kat { FakeKind::Kat } else { FakeKind::Don },
                        x,
                        y,
                        false,
                        None,
                        false,
                    ),
                    GimmickTool::RedLine => {
                        gimmicks::red_line(t, gimmicks::base_bpm_at(&base, t as f64), &cfg)
                    }
                    _ => unreachable!("walls are built above"),
                };
                if on_notes {
                    // The note under it is the chart's own.
                    built.objects.retain(|o| !o.is_circle());
                }
                plan.timing.extend(built.timing);
                plan.objects.extend(built.objects);
            }
        }
        // A circle on a millisecond that already holds one would sit invisible under it.
        let taken: std::collections::HashSet<i64> = self
            .chart
            .objects
            .iter()
            .filter(|o| o.is_circle())
            .map(|o| o.time as i64)
            .collect();
        plan.objects
            .retain(|o| !(o.is_circle() && taken.contains(&(o.time as i64))));
        gimmicks::carry_active_state(&mut plan.timing, &self.chart.timing);
        for p in &plan.timing {
            if let Some(why) = p.problem() {
                return Err(why);
            }
        }
        Ok(plan)
    }

    /// Runs a plan as one undo step.
    pub fn commit_plan(&mut self, plan: Plan) {
        if let Some(cmd) = plan_command(plan) {
            self.history.run(&mut self.chart, cmd);
        }
    }

    /// Plans and commits. Returns what was written.
    pub fn apply_gimmick(&mut self, tool: GimmickTool, target: Target) -> Result<String, String> {
        let plan = self.plan_gimmick(tool, target)?;
        if plan.is_empty() {
            return Err(tr!("nothing to write").into());
        }
        let said = plan.summary();
        if let Some(cmd) = plan_command(plan) {
            self.history
                .run_checked(&mut self.chart, cmd, Chart::validate)?;
        }
        Ok(said)
    }
}

/// A plan as one command, if it does anything.
fn plan_command(plan: Plan) -> Option<Command> {
    let mut steps = Vec::new();
    if !plan.remove.is_empty() {
        steps.push(Command::RemoveTiming(plan.remove));
    }
    if !plan.timing.is_empty() {
        steps.push(Command::InsertTiming(plan.timing));
    }
    if !plan.objects.is_empty() {
        steps.push(Command::InsertObjects(plan.objects));
    }
    (!steps.is_empty()).then_some(Command::Composite(steps))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::chart::{Chart, tests::MAP};
    use crate::editor::svt;
    use crate::editor::timing;
    use std::path::PathBuf;

    fn editor() -> Editor {
        Editor::new(Chart::parse(MAP), PathBuf::from("t.osu"))
    }

    #[test]
    fn a_tool_at_the_playhead_is_one_undo_step() {
        let mut e = editor();
        let (lines, objects) = (e.chart.timing.len(), e.chart.objects.len());
        e.time = 4000.0;
        let said = e
            .apply_gimmick(GimmickTool::BarlineNote, Target::Playhead(false))
            .unwrap();
        assert!(said.contains("2 lines"), "{said}");
        assert_eq!(e.chart.timing.len(), lines + 2);
        assert_eq!(e.chart.objects.len(), objects + 1);
        assert!(e.undo());
        assert_eq!(
            (e.chart.timing.len(), e.chart.objects.len()),
            (lines, objects)
        );
    }

    #[test]
    fn the_base_is_taken_once_and_not_from_the_gimmicked_chart() {
        let mut e = editor();
        e.time = 4000.0;
        e.apply_gimmick(GimmickTool::BarlineNote, Target::Playhead(false))
            .unwrap();
        let base_len = e.base.as_ref().unwrap().len();
        e.time = 8000.0;
        e.apply_gimmick(GimmickTool::BarlineNote, Target::Playhead(false))
            .unwrap();
        assert_eq!(e.base.as_ref().unwrap().len(), base_len);
        assert!(!e.base_looks_gimmicked());
        e.reset_base();
        assert!(
            e.base_looks_gimmicked(),
            "now the base holds 60000 BPM lines"
        );
    }

    #[test]
    fn a_tool_on_the_selection_writes_no_second_note() {
        let mut e = editor();
        let id = e.chart.objects.iter().find(|o| o.is_circle()).unwrap().id;
        e.selection = [id].into();
        let n = e.chart.objects.len();
        e.apply_gimmick(GimmickTool::BarlineNote, Target::Selection)
            .unwrap();
        assert_eq!(e.chart.objects.len(), n);
        e.selection.clear();
        assert!(
            e.apply_gimmick(GimmickTool::FakeSlider, Target::Selection)
                .is_err()
        );
    }

    #[test]
    fn a_wall_replaces_the_green_lines_it_covers_and_undoes_whole() {
        let mut e = editor();
        let before: Vec<(f64, f64, i32)> = e
            .chart
            .timing
            .iter()
            .map(|p| (p.time, p.beat_length, p.uninherited))
            .collect();
        let objects = e.chart.objects.len();
        e.apply_gimmick(GimmickTool::AntiBarline, Target::Selection)
            .unwrap();
        assert!(e.chart.timing.len() > before.len());
        assert_eq!(e.chart.objects.len(), objects, "a wall writes timing only");
        assert!(e.undo());
        let after: Vec<(f64, f64, i32)> = e
            .chart
            .timing
            .iter()
            .map(|p| (p.time, p.beat_length, p.uninherited))
            .collect();
        assert_eq!(after, before);
    }

    #[test]
    fn a_bad_configuration_is_refused_before_anything_is_written() {
        let mut e = editor();
        e.gimmick.gimmick_bpm = -1.0;
        let lines = e.chart.timing.len();
        assert!(
            e.apply_gimmick(GimmickTool::BarlineNote, Target::Playhead(true))
                .is_err()
        );
        assert_eq!(e.chart.timing.len(), lines);
    }

    /// Every tool, on a real map, in the middle of it: the chart still validates and the game
    /// still reads what was written, and one undo takes it all back. Run with `--ignored`.
    #[test]
    #[ignore = "needs a folder of .osu files in TAIKO_CORPUS"]
    fn corpus_tools_leave_a_chart_the_game_reads() {
        let Some(dir) = std::env::var_os("TAIKO_CORPUS") else {
            panic!("set TAIKO_CORPUS to a folder of .osu files");
        };
        let (mut maps, mut ran) = (0, 0);
        for entry in std::fs::read_dir(dir).unwrap().flatten().take(120) {
            let path = entry.path();
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            if path.extension().is_none_or(|e| e != "osu") {
                continue;
            }
            let chart = Chart::parse(&text);
            if chart.objects.len() < 8 || chart.timing.is_empty() {
                continue;
            }
            maps += 1;
            let mid = chart.objects[chart.objects.len() / 2].time;
            for tool in GimmickTool::ALL {
                let mut e = Editor::new(chart.clone(), path.clone());
                e.time = mid;
                // A few notes around the middle selected, the rest left alone.
                let ids: Vec<u64> = e
                    .chart
                    .objects
                    .iter()
                    .filter(|o| o.is_circle() && (o.time - mid).abs() < 4000.0)
                    .map(|o| o.id)
                    .collect();
                e.selection = ids.into_iter().collect();
                let target = if tool.is_wall() || tool == GimmickTool::RedLine {
                    Target::Selection
                } else {
                    Target::Playhead(false)
                };
                let before = e.chart.to_text().unwrap();
                let Ok(said) = e.apply_gimmick(tool, target) else {
                    continue;
                };
                ran += 1;
                let name = path.display();
                assert!(e.chart.validate().is_ok(), "{name} {tool:?} {said}");
                let out = e.chart.to_text().unwrap();
                assert!(
                    crate::beatmap::from_text(&out).is_ok(),
                    "{name} {tool:?}: the game can't read it"
                );
                assert!(e.undo());
                assert_eq!(e.chart.to_text().unwrap(), before, "{name} {tool:?}: undo");
            }
            let mut e = Editor::new(chart.clone(), path.clone());
            e.time = mid;
            let before = e.chart.to_text().unwrap();
            let notes: Vec<f64> = e.chart.objects.iter().map(|o| o.time).collect();
            let beat = timing::beat_length_at(&e.chart.timing, mid);
            let segment = svt::segment_between(&e.chart.timing, mid, mid + 4.0 * beat);
            let plan = svt::plan(
                &e.chart.timing,
                &notes,
                &[segment],
                &svt::SvtParams {
                    hits: false,
                    snaps: true,
                    ..svt::SvtParams::default()
                },
            );
            if let Ok(plan) = plan
                && !plan.timing.is_empty()
            {
                e.commit_plan(plan);
                ran += 1;
                assert!(crate::beatmap::from_text(&e.chart.to_text().unwrap()).is_ok());
                assert!(e.undo());
                assert_eq!(e.chart.to_text().unwrap(), before);
            }
        }
        println!("{maps} maps, {ran} tool runs");
        assert!(maps > 0 && ran > 0);
    }
}
