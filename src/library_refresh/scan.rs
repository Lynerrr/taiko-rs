use crate::library::{self, Entry, ScanProgress, ScanShown, Scanned};
use std::path::PathBuf;
use std::sync::{
    Arc,
    mpsc::{Receiver, TryRecvError},
};
use std::time::Instant;

type Worker = (Receiver<Scanned>, Arc<ScanProgress>);

enum Phase {
    Startup,
    Checking,
    Refresh { asked: bool },
}

struct Running {
    worker: Worker,
    phase: Phase,
}

#[derive(Default)]
pub(crate) struct LibraryScan {
    running: Option<Running>,
    refreshed_at: Option<Instant>,
}

pub(super) enum Completion {
    Install(Vec<Entry>),
    Check(Vec<Entry>, Option<bool>),
}

impl LibraryScan {
    pub(crate) fn new(worker: Option<Worker>) -> Self {
        Self {
            running: worker.map(|worker| Running {
                worker,
                phase: Phase::Startup,
            }),
            refreshed_at: None,
        }
    }

    pub(crate) fn restart(&mut self, roots: Vec<PathBuf>) {
        self.running = Some(Running {
            worker: library::start_scan(roots),
            phase: Phase::Startup,
        });
    }

    pub(crate) fn is_running(&self) -> bool {
        self.running.is_some()
    }

    #[cfg(test)]
    pub(crate) fn is_checking(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|scan| !matches!(scan.phase, Phase::Startup))
    }

    pub(crate) fn progress(&self) -> Option<&Arc<ScanProgress>> {
        self.running.as_ref().map(|scan| &scan.worker.1)
    }

    pub(super) fn recently_refreshed(&self, now: Instant) -> bool {
        self.refreshed_at
            .is_some_and(|t| now.saturating_duration_since(t) < super::FOCUS_EVERY)
    }

    pub(super) fn request_report(&mut self) -> bool {
        if let Some(Running {
            phase: Phase::Refresh { asked },
            ..
        }) = &mut self.running
        {
            *asked = true;
            return true;
        }
        false
    }

    pub(super) fn refresh(&mut self, roots: Vec<PathBuf>, asked: bool) {
        self.running = Some(Running {
            worker: library::start_scan(roots),
            phase: Phase::Refresh { asked },
        });
        self.refreshed_at = Some(Instant::now());
    }

    // A custom move already reports its changes and can legitimately leave an empty folder.
    pub(crate) fn check_silently(&mut self) {
        if let Some(scan) = &mut self.running {
            scan.phase = Phase::Checking;
        }
    }

    /// Consume at most one message per frame. Keep the worker alive after the early cache.
    pub(super) fn poll(&mut self, shown: &mut Option<ScanShown>) -> Option<Completion> {
        let scan = self.running.as_mut()?;
        let (rx, progress) = &scan.worker;
        if matches!(scan.phase, Phase::Startup) {
            *shown = Some(progress.shown());
        }
        let result = match rx.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Ok(Scanned::Cached(entries)) => {
                if !matches!(scan.phase, Phase::Startup) {
                    return None;
                }
                scan.phase = Phase::Checking;
                return Some(Completion::Install(entries));
            }
            Err(TryRecvError::Disconnected) => match scan.phase {
                Phase::Startup => Some(Completion::Install(Vec::new())),
                _ => None,
            },
            Ok(Scanned::Done(entries)) => Some(match scan.phase {
                Phase::Startup => Completion::Install(entries),
                Phase::Checking => Completion::Check(entries, None),
                Phase::Refresh { asked } => Completion::Check(entries, Some(asked)),
            }),
        };
        self.running = None;
        result
    }
}

pub(super) enum Reconciliation {
    Rebuild {
        checked: Vec<Entry>,
        seen: Vec<bool>,
        added: usize,
        changed: usize,
        gone: usize,
    },
    KeepSlots {
        fresh: Vec<Entry>,
        rewrites: Vec<(usize, Entry)>,
        discarded: Vec<Entry>,
        gone: Vec<PathBuf>,
    },
}

pub(super) fn reconcile(
    library: &[Entry],
    mut checked: Vec<Entry>,
    can_rebuild: bool,
) -> Reconciliation {
    let mut index: std::collections::HashMap<&std::ffi::OsStr, usize> =
        std::collections::HashMap::with_capacity(library.len());
    for (i, e) in library.iter().enumerate() {
        index.insert(e.path.as_os_str(), i);
    }
    let mut seen = vec![false; library.len()];
    // The scan's cache keeps a set while its folder's time holds, and a file rewritten in
    // place doesn't move it: a map that differs from the list is read again from the disk.
    for e in &mut checked {
        let Some(&i) = index.get(e.path.as_os_str()) else {
            continue;
        };
        seen[i] = true;
        let old = &library[i];
        if (old.size, old.modified) != (e.size, e.modified)
            && library::file_stats(&e.path) != (e.size, e.modified)
            && let Some(meta) = crate::beatmap::read_meta_file(&e.path)
        {
            *e = Entry::new(e.path.clone(), meta);
        }
    }
    let gone: Vec<PathBuf> = library
        .iter()
        .enumerate()
        .filter(|(i, e)| !seen[*i] && !e.path.is_file())
        .map(|(_, e)| e.path.clone())
        .collect();
    if !gone.is_empty() && can_rebuild {
        let (mut added, mut changed) = (0, 0);
        for e in &checked {
            match index.get(e.path.as_os_str()).map(|&i| &library[i]) {
                None => added += 1,
                Some(old) if (old.size, old.modified) != (e.size, e.modified) => changed += 1,
                Some(_) => {}
            }
        }
        return Reconciliation::Rebuild {
            checked,
            seen,
            added,
            changed,
            gone: gone.len(),
        };
    }
    let mut fresh = Vec::new();
    let mut rewrites = Vec::new();
    let mut discarded = Vec::new();
    for entry in checked {
        match index.get(entry.path.as_os_str()).copied() {
            Some(i) => {
                let old = &library[i];
                if (old.size, old.modified) != (entry.size, entry.modified) {
                    rewrites.push((i, entry));
                } else {
                    discarded.push(entry);
                }
            }
            None => fresh.push(entry),
        }
    }
    Reconciliation::KeepSlots {
        fresh,
        rewrites,
        discarded,
        gone,
    }
}
