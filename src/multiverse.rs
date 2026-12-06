//! `taiko_logic::multiverse`, and the client's configured universes and note colours: the
//! crate keeps no process-wide settings, so they are kept here (from the config, for every
//! thread).

use std::sync::RwLock;
use std::sync::atomic::{AtomicUsize, Ordering};

pub use taiko_logic::multiverse::*;

static CURRENT: RwLock<[Universe; COUNT]> = RwLock::new([Universe::CLASSIC; COUNT]);
static ACTIVE_COUNT: AtomicUsize = AtomicUsize::new(COUNT);
static NOTE_COLOURS: RwLock<Colours> = RwLock::new(Colours::CLASSIC);

/// The universes Multiverse plays are drawn with (from the config).
#[inline]
pub fn set(all: [Universe; COUNT]) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = all;
}

#[inline]
pub fn get() -> [Universe; COUNT] {
    *CURRENT.read().unwrap_or_else(|e| e.into_inner())
}

/// Active playfield count (`2..=8`) configured for Multiverse.
#[inline]
pub fn set_count(count: usize) {
    ACTIVE_COUNT.store(clamp_count(count), Ordering::Relaxed);
}

#[inline]
pub fn get_count() -> usize {
    clamp_count(ACTIVE_COUNT.load(Ordering::Relaxed))
}

/// The configured note colours of plays without Multiverse (Settings > View), for threads not
/// building a frame (`game::Look`).
pub fn set_note_colours(colours: Colours) {
    *NOTE_COLOURS.write().unwrap_or_else(|e| e.into_inner()) = colours;
}

pub fn configured_note_colours() -> Colours {
    *NOTE_COLOURS.read().unwrap_or_else(|e| e.into_inner())
}
