//! What lib.rs showed on the main menu: the update badge.

/// The badge for an update to install: the build called `build` (`Status::Available::name`).
pub(crate) fn update_badge(build: &str) -> String {
    tr!("update {build}  Ctrl+U", "アップデート {build}  Ctrl+U", "обновить {build}  Ctrl+U"; [] [build])
}

/// The badge while the update downloads (`p` 0..1).
pub(crate) fn updating_badge(p: f32) -> String {
    let p = p * 100.0;
    tr!("updating {p:.0}%", "更新中 {p:.0}%", "обновление {p:.0}%"; [] [p])
}

/// The badge once an update is installed in the background and waits for a manual restart.
pub(crate) fn restart_update_badge() -> String {
    tr!(
        "restart to update  Ctrl+U",
        "再起動して更新  Ctrl+U",
        "перезапустить  Ctrl+U"
    )
    .into()
}
