//! Collections in the song select: the list of them (Ctrl+L, the "Collection" button), putting
//! the selected difficulty or song in one (its right-click menu, a long press on a phone), and
//! making, renaming, moving, deleting and copying them.

#[allow(unused_imports)]
use crate::*;

use crate::collections::{self, BadName, Finder, MapRef, Own};
use crate::ui::{NameFor, Naming, PickList, Shown};

impl State {
    /// Lists the collections (with osu!'s brought in again first, once `db` is read) and the
    /// library's maps in each. Returns whether the collection list was refreshed.
    pub(crate) fn show_collections(&mut self, db: Option<&osudb::OsuDb>) -> bool {
        let now = unix_now();
        let mirrored =
            db.is_some_and(|db| store::with(|s| collections::mirror_osu(s, db, now)) == Some(true));
        if mirrored {
            eprintln!("collection.db: osu!'s collections brought in again");
        }
        if db.is_some() && !mirrored && self.collections_read {
            return false;
        }
        match store::with(|s| s.collections()) {
            Some(all) => {
                self.collections = all;
                self.collections_read = true;
            }
            // Without the database: the player's own from this run, and osu!'s as they are now.
            None => {
                let osu = match db {
                    Some(db) => collections::from_osu(db),
                    None => self
                        .collections
                        .iter()
                        .filter(|c| c.source == collections::Source::Osu)
                        .cloned()
                        .collect(),
                };
                self.collections
                    .retain(|c| c.source == collections::Source::Local);
                self.collections.extend(osu);
            }
        }
        self.list_collections();
        eprintln!(
            "{} collections with maps here",
            self.select
                .collections
                .iter()
                .filter(|c| !c.maps.is_empty())
                .count()
        );
        true
    }

    /// Song select's list of `self.collections`: the player's own, then osu!'s with maps here.
    /// The one shown stays shown.
    pub(crate) fn list_collections(&mut self) {
        if self.collections.is_empty() {
            self.select.collections.clear();
            self.select.can_export = false;
            self.select.collection = None;
            return;
        }
        // The one shown, else the one kept from the last run (osu!'s can come later).
        let shown = self
            .select
            .collection
            .and_then(|k| self.select.collections.get(k))
            .map(|c| (c.name.clone(), c.own))
            .or_else(|| kept_collection(&self.cfg.collection));
        // The player's own follow their maps when they're moved or updated.
        let finder = Finder::new(&self.library);
        let own = collections::own_len(&self.collections);
        let mut moved = false;
        for c in &mut self.collections[..own] {
            moved |= collections::repoint(c, &finder, &self.library);
        }
        if moved {
            self.keep_own_collections();
        }
        let found = collections::find_with(&self.collections, &finder);
        self.select.collections = self
            .collections
            .iter()
            .zip(found)
            .map(|(c, f)| Shown {
                name: c.name.clone(),
                own: c.source == collections::Source::Local,
                maps: f.entries,
                missing: f.missing,
            })
            .filter(|c| c.own || !c.maps.is_empty())
            .collect();
        self.select.can_export = own > 0 && self.osu_collection_db().is_some();
        self.select.collection = shown.and_then(|(name, own)| {
            self.select
                .collections
                .iter()
                .position(|c| c.name == name && c.own == own)
        });
        self.remember_collection();
    }

    /// Keeps the collection shown in config.txt for the next run. One that isn't here (yet:
    /// osu!'s are read later) stays kept until another is picked.
    pub(crate) fn remember_collection(&mut self) {
        let Some(c) = self
            .select
            .collection
            .and_then(|k| self.select.collections.get(k))
        else {
            return;
        };
        let kept = format!("{}:{}", if c.own { "own" } else { "osu" }, c.name);
        if self.cfg.collection != kept {
            self.cfg.collection = kept;
            self.cfg.save();
        }
    }

    /// Shows every song again from now on, and keeps that for the next run.
    fn forget_collection(&mut self) {
        self.select.collection = None;
        if !self.cfg.collection.is_empty() {
            self.cfg.collection.clear();
            self.cfg.save();
        }
    }

    /// Where song select's collection `k` is in `self.collections`.
    fn collection_at(&self, k: usize) -> Option<usize> {
        let c = self.select.collections.get(k)?;
        let source = if c.own {
            collections::Source::Local
        } else {
            collections::Source::Osu
        };
        self.collections
            .iter()
            .position(|s| s.source == source && s.name == c.name)
    }

    /// Keeps the player's own collections in `taiko.db`, lists them again, and the songs shown
    /// if the one shown changed.
    fn collections_changed(&mut self) {
        if !self.keep_own_collections() && !cfg!(test) {
            self.toast(
                tr!(
                    "collections can't be kept this run: taiko.db couldn't be read",
                    "taiko.db を読み込めないため、今回はコレクションを保存できません",
                    "Не удалось прочитать taiko.db. Коллекции в этом сеансе не сохранятся."
                )
                .into(),
            );
        }
        self.list_collections();
        self.select.refilter(&self.library);
    }

    /// Writes the player's own collections to `taiko.db`; whether they were. Not before they
    /// were read from it: what this run has would replace what's there.
    fn keep_own_collections(&mut self) -> bool {
        if !self.collections_read {
            return false;
        }
        let own = &self.collections[..collections::own_len(&self.collections)];
        let now = unix_now();
        store::with(|s| {
            s.transaction(|s| s.write_collections(collections::Source::Local, own, now))
        })
        .is_some()
    }

    pub(crate) fn open_collections(&mut self) {
        self.select.list = PickList::Collections;
        self.select.picker = Some(self.select.collection.map(|c| c + 1).unwrap_or(0));
    }

    /// From the song's right-click menu: the player's collections to put the menu's difficulty
    /// (or its whole song) in.
    pub(crate) fn start_collecting(&mut self, whole: bool) {
        let Some(i) = self.select.menu_map() else {
            return;
        };
        self.select.menu = None;
        let maps = if whole {
            let song = self.library[i].set_key();
            self.library
                .iter()
                .enumerate()
                .filter(|(_, e)| e.set_key() == song)
                .map(|(j, _)| j)
                .collect()
        } else {
            vec![i]
        };
        self.select.list = PickList::AddTo(maps);
        self.select.picker = Some(0);
    }

    /// Ctrl+K: the player's collections to put the selected difficulty in.
    pub(crate) fn collect_selected(&mut self) {
        if let Some(i) = self.select.selected() {
            self.select.list = PickList::AddTo(vec![i]);
            self.select.picker = Some(0);
        }
    }

    /// Row `i` of a collections list picked.
    pub(crate) fn pick_collection_row(&mut self, i: usize) {
        let own = self.select.own_collections();
        match self.select.list.clone() {
            PickList::Collections => {
                let n = self.select.collections.len();
                if i == n + 1 {
                    self.start_naming(NameFor::New(Vec::new()));
                } else if i == n + 2 {
                    self.select.list = PickList::Export;
                    self.select.picker = Some(1);
                } else {
                    self.select.pick_collection(i, &self.library);
                    if self.select.collection.is_some() {
                        self.remember_collection();
                    } else {
                        self.forget_collection();
                    }
                }
            }
            PickList::AddTo(maps) => {
                if i >= own {
                    self.start_naming(NameFor::New(maps));
                } else {
                    self.select.picker = None;
                    self.collect(i, &maps);
                }
            }
            PickList::Manage(k) => self.manage_collection(k, i),
            PickList::Delete(k) => {
                if i == 0 {
                    self.delete_collection(k);
                } else {
                    self.back_to_collections(k);
                }
            }
            PickList::Export => {
                if i == 0 {
                    self.export_collections();
                }
                let n = self.select.collections.len();
                self.select.list = PickList::Collections;
                self.select.picker = Some(n + 2);
            }
        }
    }

    /// What can be done with song select's collection `k` (its "..." or Tab).
    pub(crate) fn open_collection_menu(&mut self, k: usize) {
        if k < self.select.collections.len() {
            self.select.list = PickList::Manage(k);
            self.select.picker = Some(0);
        }
    }

    fn back_to_collections(&mut self, k: usize) {
        self.select.list = PickList::Collections;
        self.select.picker = Some((k + 1).min(self.select.collections.len()));
    }

    /// Row `row` of collection `k`'s own list.
    fn manage_collection(&mut self, k: usize, row: usize) {
        let Some(c) = self.select.collections.get(k) else {
            return;
        };
        if row == self.select.picker_len().saturating_sub(1) && c.missing > 0 {
            self.download_missing(k);
            return;
        }
        if !c.own {
            self.copy_collection(k);
            return;
        }
        match row {
            0 => self.start_naming(NameFor::Rename(k)),
            1 | 2 => self.move_collection(k, row == 1),
            _ => {
                self.select.list = PickList::Delete(k);
                self.select.picker = Some(1);
            }
        }
    }

    fn start_naming(&mut self, then: NameFor) {
        let text = match &then {
            NameFor::Rename(k) => self
                .select
                .collections
                .get(*k)
                .map(|c| c.name.clone())
                .unwrap_or_default(),
            NameFor::New(_) => String::new(),
        };
        self.select.picker = None;
        self.select.naming = Some(Naming { text, then });
    }

    /// Keys while a collection's name is typed: Enter keeps it, Esc doesn't.
    pub(crate) fn collection_naming_key(&mut self, code: KeyCode, text: Option<&str>) {
        let Some(naming) = &mut self.select.naming else {
            return;
        };
        match code {
            KeyCode::Escape => {
                let then = self.select.naming.take().map(|n| n.then);
                if let Some(NameFor::Rename(k)) = then {
                    self.open_collection_menu(k);
                }
            }
            KeyCode::Enter | KeyCode::NumpadEnter => {
                let Some(Naming { text, then }) = self.select.naming.take() else {
                    return;
                };
                let done = match then.clone() {
                    NameFor::New(maps) => self.new_collection(&text, &maps),
                    NameFor::Rename(k) => self.rename_collection(k, &text),
                };
                if let Err(e) = done {
                    self.toast(match e {
                        BadName::Empty => tr!("a collection needs a name", "コレクション名を入力してください", "У коллекции должно быть имя").into(),
                        BadName::Taken => {
                            let name = text.trim();
                            tr!("there's a collection called {name} already", "「{name}」というコレクションはすでにあります", "Коллекция «{name}» уже существует"; [] [name])
                        }
                    });
                    self.select.naming = Some(Naming { text, then });
                }
            }
            KeyCode::Backspace => {
                naming.text.pop();
            }
            KeyCode::Delete => naming.text.clear(),
            KeyCode::KeyA if self.modifiers_ctrl => naming.text.clear(),
            _ => {
                if let Some(text) = text {
                    let room = collections::MAX_NAME.saturating_sub(naming.text.chars().count());
                    naming
                        .text
                        .extend(text.chars().filter(|c| !c.is_control()).take(room));
                }
            }
        }
    }

    /// Library entries `maps` as a collection keeps them; the ones whose file can't be read are
    /// left out.
    fn map_refs(&self, maps: &[usize]) -> Vec<(usize, MapRef)> {
        maps.iter()
            .filter_map(|&i| Some((i, MapRef::of(self.library.get(i)?)?)))
            .collect()
    }

    fn unreadable_maps_notice(&self, maps: &[usize]) -> String {
        if maps
            .iter()
            .any(|&i| self.library.get(i).is_some_and(Entry::is_tja))
        {
            tr!(
                "TJA charts can't be put in collections",
                "TJA 譜面はコレクションに追加できません",
                "Карты TJA нельзя добавить в коллекцию"
            )
            .into()
        } else {
            tr!(
                "the map's file can't be read",
                "譜面ファイルを読み込めません",
                "Не удалось прочитать файл карты"
            )
            .into()
        }
    }

    fn new_collection(&mut self, name: &str, maps: &[usize]) -> Result<(), BadName> {
        let refs: Vec<MapRef> = self.map_refs(maps).into_iter().map(|(_, m)| m).collect();
        if !maps.is_empty() && refs.is_empty() {
            self.toast(self.unreadable_maps_notice(maps));
            return Ok(());
        }
        let added = refs.len();
        Own(&mut self.collections).add(name, refs)?;
        let name = name.trim();
        self.collections_changed();
        self.toast(match added {
            0 => tr!("collection {name} made", "コレクション「{name}」を作成しました", "Коллекция «{name}» создана"; [] [name]),
            1 => tr!("put in {name}, a new collection", "新しいコレクション「{name}」に追加", "Добавлено в новую коллекцию «{name}»"; [] [name]),
            n => tr!("{n} difficulties put in {name}, a new collection", "新しいコレクション「{name}」に譜面 {n} 件を追加", "Карт добавлено в новую коллекцию «{name}» — {n}"; [] [n, name]),
        });
        Ok(())
    }

    fn rename_collection(&mut self, k: usize, name: &str) -> Result<(), BadName> {
        let Some(at) = self.collection_at(k) else {
            return Ok(());
        };
        Own(&mut self.collections).rename(at, name)?;
        // The list keeps showing it under its new name.
        if self.select.collection == Some(k) {
            self.select.collections[k].name =
                name.trim().chars().take(collections::MAX_NAME).collect();
        }
        self.collections_changed();
        self.back_to_collections(k);
        Ok(())
    }

    fn move_collection(&mut self, k: usize, up: bool) {
        let Some(at) = self.collection_at(k) else {
            return;
        };
        let to = Own(&mut self.collections).shift(at, up);
        self.collections_changed();
        // The cursor goes with it.
        self.back_to_collections(to);
    }

    fn delete_collection(&mut self, k: usize) {
        let Some(at) = self.collection_at(k) else {
            return;
        };
        let name = self.collections[at].name.clone();
        if self.select.collection == Some(k) {
            self.forget_collection();
        }
        Own(&mut self.collections).delete(at);
        self.collections_changed();
        self.back_to_collections(k.min(self.select.collections.len()));
        self.toast(tr!("collection {name} deleted (its maps stay)", "コレクション「{name}」を削除しました（譜面は残ります）", "Коллекция «{name}» удалена, карты сохранены"; [] [name]));
    }

    fn copy_collection(&mut self, k: usize) {
        let Some(at) = self.collection_at(k) else {
            return;
        };
        let Some(to) = Own(&mut self.collections).copy(at) else {
            return;
        };
        let name = self.collections[to].name.clone();
        self.collections_changed();
        self.back_to_collections(to);
        self.toast(tr!("copied to your collections as {name}", "コレクション「{name}」としてコピーしました", "Скопировано в ваши коллекции под именем «{name}»"; [] [name]));
    }

    /// osu!'s `collection.db` beside a Songs folder in use (by its `osu!.db`), if there's one.
    fn osu_collection_db(&self) -> Option<PathBuf> {
        self.song_dirs
            .iter()
            .filter_map(|d| d.parent())
            .find(|p| p.join("osu!.db").is_file())
            .map(|p| p.join("collection.db"))
    }

    /// Writes the player's own collections into osu!'s `collection.db`, unless osu! is open.
    fn export_collections(&mut self) {
        let Some(path) = self.osu_collection_db() else {
            return;
        };
        if collections::osu_running() {
            self.toast(
                tr!(
                    "close osu! first: it writes collection.db again when it closes",
                    "先に osu! を終了してください。終了時に collection.db が上書きされます",
                    "Сначала закройте osu!: при выходе она перезаписывает collection.db"
                )
                .into(),
            );
            return;
        }
        let finder = Finder::new(&self.library);
        let library = &self.library;
        // Each map's MD5 now: a map updated in place has another.
        let md5_of = |m: &MapRef| {
            finder
                .at(m)
                .and_then(|i| std::fs::read(&library[i].path).ok())
                .map_or_else(|| m.md5.clone(), |b| download::md5_hex(&b))
        };
        let own = &self.collections[..collections::own_len(&self.collections)];
        let text = match collections::export_to_osu(&path, own, md5_of) {
            Ok(done) => {
                let mut text = match done.added {
                    1 => tr!(
                        "1 collection put in osu!",
                        "コレクション 1 件を osu! に追加",
                        "В osu! добавлена 1 коллекция"
                    )
                    .to_string(),
                    n => {
                        tr!("{n} collections put in osu!", "コレクション {n} 件を osu! に追加", "Коллекций добавлено в osu! — {n}"; [] [n])
                    }
                };
                if done.merged > 0 {
                    let merged = done.merged;
                    text += &tr!(", {merged} of osu!'s gained maps", "、osu! のコレクション {merged} 件に譜面を追加", ", в коллекции osu! добавлены карты ({merged})"; [] [merged]);
                }
                text + tr!(
                    " (the old collection.db is kept as collection.db.bak)",
                    "（古い collection.db は collection.db.bak に保存されます）",
                    " (старый файл сохранён как collection.db.bak)"
                )
            }
            Err(e) => {
                tr!("export to osu! failed: {e}", "osu! へのエクスポートに失敗しました: {e}", "Не удалось экспортировать в osu!: {e}"; [] [e])
            }
        };
        eprintln!("{text}");
        self.toast(text);
    }

    /// Downloads the sets of collection `k`'s maps that aren't here (the ones with a set ID).
    fn download_missing(&mut self, k: usize) {
        let Some(at) = self.collection_at(k) else {
            return;
        };
        let finder = Finder::new(&self.library);
        let sets = collections::missing_sets(&self.collections[at], &finder);
        self.select.picker = None;
        if sets.is_empty() {
            self.toast(
                tr!(
                    "the maps not here have no set ID to download them by",
                    "見つからない譜面には、ダウンロードに必要なセット ID がありません",
                    "Неизвестны ID наборов отсутствующих карт для загрузки"
                )
                .into(),
            );
            return;
        }
        self.toast(match sets.len() {
            1 => tr!("downloading 1 set", "1 セットをダウンロード中", "Скачивается 1 набор").into(),
            n => tr!("downloading {n} sets", "{n} セットをダウンロード中", "Скачивается наборов — {n}"; [] [n]),
        });
        for (id, folder) in sets {
            // "123 Artist - Title", as osu! names a set's folder.
            let name = folder
                .split_once(' ')
                .filter(|(n, _)| n.parse::<u32>().is_ok())
                .map_or(folder.as_str(), |(_, rest)| rest);
            let (artist, title) = name.split_once(" - ").unwrap_or(("", name));
            self.start_download(download::SetInfo {
                id,
                artist: artist.to_string(),
                title: title.to_string(),
                creator: String::new(),
                status: String::new(),
                diffs: Vec::new(),
                play_count: 0,
                favourite_count: 0,
                rating: 0.0,
                ranked_date: String::new(),
                custom: None,
            });
        }
    }

    /// Puts `maps` in the player's collection `k`, or takes them out if they're all in it.
    fn collect(&mut self, k: usize, maps: &[usize]) {
        let Some(at) = self.collection_at(k) else {
            return;
        };
        let refs = self.map_refs(maps);
        if refs.is_empty() {
            self.toast(self.unreadable_maps_notice(maps));
            return;
        }
        let finder = Finder::new(&self.library);
        let name = self.collections[at].name.clone();
        let added = Own(&mut self.collections).toggle(at, &refs, &finder);
        self.collections_changed();
        self.toast(if added {
            tr!("put in {name}", "「{name}」に追加しました", "Добавлено в «{name}»"; [] [name])
        } else {
            tr!("taken out of {name}", "「{name}」から削除しました", "Убрано из «{name}»"; [] [name])
        });
    }

    /// Keys on an open collections list (not the sorts).
    pub(crate) fn collections_list_key(&mut self, code: KeyCode, cursor: usize) {
        let row = cursor
            .checked_sub(1)
            .filter(|&k| k < self.select.collections.len());
        match (&self.select.list, code, row) {
            (PickList::Collections, KeyCode::Tab, Some(k)) => self.open_collection_menu(k),
            (PickList::Collections, KeyCode::F2, Some(k)) if self.select.collections[k].own => {
                self.start_naming(NameFor::Rename(k))
            }
            (PickList::Collections, KeyCode::Delete, Some(k)) if self.select.collections[k].own => {
                self.select.list = PickList::Delete(k);
                self.select.picker = Some(1);
            }
            (PickList::Collections, KeyCode::ArrowUp | KeyCode::ArrowDown, Some(k))
                if self.modifiers_ctrl && self.select.collections[k].own =>
            {
                self.move_collection(k, code == KeyCode::ArrowUp)
            }
            (
                PickList::Manage(k) | PickList::Delete(k),
                KeyCode::Escape | KeyCode::Backspace,
                _,
            ) => {
                let k = *k;
                self.back_to_collections(k)
            }
            (PickList::Export, KeyCode::Escape | KeyCode::Backspace, _) => {
                self.select.list = PickList::Collections;
                self.select.picker = Some(self.select.collections.len() + 2);
            }
            _ => self.list_key(code, cursor),
        }
    }

    /// Moving through an open list, picking a row and closing it.
    pub(crate) fn list_key(&mut self, code: KeyCode, cursor: usize) {
        let n = self.select.picker_len().max(1);
        match code {
            KeyCode::ArrowUp => self.select.picker = Some(cursor.saturating_sub(1)),
            KeyCode::ArrowDown => self.select.picker = Some((cursor + 1).min(n - 1)),
            KeyCode::PageUp => self.select.picker = Some(cursor.saturating_sub(10)),
            KeyCode::PageDown => self.select.picker = Some((cursor + 10).min(n - 1)),
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => {
                self.pick_collection_row(cursor)
            }
            KeyCode::Escape | KeyCode::Backspace => self.select.picker = None,
            _ => {}
        }
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// A collection's name being typed, over the song select.
pub(crate) fn draw_collection_naming(c: &mut Canvas, naming: &Naming) {
    c.hits.clear();
    let w = c.width;
    c.rect(0.0, 0.0, w, 480.0, rgba(0x000000, 0.85));
    let bw = (w - 32.0).min(460.0);
    let (bx, inner) = ((w - bw) / 2.0, bw - 32.0);
    c.round_rect(
        [bx, 140.0],
        [bw, 164.0],
        10.0,
        rgba(0x15151d, 0.98),
        rgba(accent(), 0.8),
        1.5,
    );
    let (title, note) = match &naming.then {
        NameFor::Rename(_) => (
            tr!(
                "Rename the collection",
                "コレクション名を変更",
                "Переименовать коллекцию"
            ),
            tr!(
                "Its maps stay in it.",
                "中の譜面は変わりません。",
                "Карты останутся в коллекции."
            ),
        ),
        NameFor::New(maps) if maps.is_empty() => (
            tr!(
                "Name the new collection",
                "新しいコレクション名を入力",
                "Введите имя новой коллекции"
            ),
            tr!(
                "Put maps in it from a song's right-click menu.",
                "曲の右クリックメニューから譜面を追加できます。",
                "Добавляйте карты через контекстное меню песни."
            ),
        ),
        NameFor::New(_) => (
            tr!(
                "Name the new collection",
                "新しいコレクション名を入力",
                "Введите имя новой коллекции"
            ),
            tr!(
                "The map goes in it. More from a song's right-click menu.",
                "この譜面を追加します。他の譜面は曲の右クリックメニューから追加できます。",
                "Карта будет добавлена. Остальные можно добавить через контекстное меню песни."
            ),
        ),
    };
    c.text_centered(
        w / 2.0,
        156.0,
        14.0,
        rgba(0xffffff, 1.0),
        &Canvas::fit(14.0, inner, title),
    );
    c.input(
        crate::text_input::Field::Collection,
        [bx + 16.0, 196.0, inner, 14.0],
        12.0,
        &naming.text,
        "",
        rgba(0xffffff, 1.0),
        false,
        true,
    );
    c.text_centered(
        w / 2.0,
        230.0,
        7.0,
        rgba(0x9a9ab0, 1.0),
        &Canvas::fit(7.0, inner, note),
    );
    c.button(
        w / 2.0 - 100.0,
        264.0,
        90.0,
        24.0,
        tr!("Save", "保存", "Сохранить"),
        9.0,
        hit::Hit::Key(KeyCode::Enter),
        true,
    );
    c.button(
        w / 2.0 + 10.0,
        264.0,
        90.0,
        24.0,
        tr!("Cancel", "キャンセル", "Отмена"),
        9.0,
        hit::Hit::Key(KeyCode::Escape),
        false,
    );
}

/// The collection kept in config.txt (`own:<name>` or `osu:<name>`): its name, and whether it's
/// the player's own.
fn kept_collection(kept: &str) -> Option<(String, bool)> {
    let (source, name) = kept.split_once(':')?;
    let own = match source {
        "own" => true,
        "osu" => false,
        _ => return None,
    };
    (!name.is_empty()).then(|| (name.to_string(), own))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adding_a_tja_chart_to_a_new_collection_does_not_create_empty_or_toast_success() {
        let mut s = crate::layout_tests::state();
        let mut e = crate::layout_tests::entry(0, 0, false);
        e.path = PathBuf::from("/maps/Song/song.tja#oni");
        let tja = Entry::from_parts(e.path, e.meta, e.size, e.modified);
        assert!(tja.is_tja());
        s.use_library(vec![tja], None);
        s.collections.clear();

        // Creating a new collection from a TJA chart must not create an empty collection
        // or show a misleading "put in ..., a new collection" toast.
        assert!(s.new_collection("My TJA", &[0]).is_ok());
        assert!(
            s.collections.is_empty(),
            "must not create an empty collection for TJA"
        );
        let toast = s.toast.as_ref().map(|t| t.text.as_str()).unwrap_or("");
        assert!(
            toast.contains("TJA"),
            "expected clear TJA notice toast, got: {toast:?}"
        );

        // Existing collection: toggling a TJA chart also gives the clear TJA notice.
        assert!(s.new_collection("Existing", &[]).is_ok());
        assert_eq!(s.collections.len(), 1);
        s.collect(0, &[0]);
        let toast = s.toast.as_ref().map(|t| t.text.as_str()).unwrap_or("");
        assert!(
            toast.contains("TJA"),
            "expected clear TJA notice toast on collect, got: {toast:?}"
        );
    }
}
