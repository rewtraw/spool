//! What was deleted or replaced, and putting it back.
//!
//! Nothing Spool takes out of the library is gone at once: the file waits in a recycle folder
//! on its own disk for a week, and is written down here with what is needed to put it back
//! where it was. Things that went together, by one press of a button, are one batch and come
//! back together.

use crate::app::{App, Event};
use crate::books::Book;
use crate::db::{now, Db};
use crate::models::{Episode, Kind, MediaFile, Title};
use crate::subs::Sidecar;
use anyhow::{anyhow, bail, Context, Result};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};

/// Deleting or removing more titles than this at once is asked about by number, and is more
/// than an assistant may do in a day.
const MANY: usize = 10;
/// So is a twentieth of a library, once it is large enough for that to say something.
const SHARE: usize = 20;
/// How many files, or titles, may be found gone at one look before Spool asks instead of
/// believing it.
const LOST_FILES: usize = 20;
const LOST_TITLES: usize = 5;
const LOSSES: &str = "losses";
const BY_ASSISTANTS: &str = "assistant_deletes";

/// What went, with what it takes to put it back.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// A film or an episode, with the subtitles beside it as (where in the title, where now).
    File { file: Box<MediaFile>, episodes: Vec<(u32, u32)>, subtitles: Vec<(String, String)> },
    Subtitle { subtitle: Sidecar, video: String },
    /// A title taken out of the library, and the files of it left on the disk.
    Title { title: Box<Title>, episodes: Vec<Episode>, files: Vec<MediaFile> },
    Book { book: Box<Book> },
}

#[derive(Clone, Debug)]
pub struct Gone {
    pub id: i64,
    pub batch: i64,
    pub ts: i64,
    /// deleted, replaced or removed.
    pub why: String,
    pub title_id: Option<i64>,
    pub name: String,
    /// Where it waits; empty for what is only a record.
    pub kept: String,
    pub size: u64,
    /// The title was monitored until this was deleted, and is to be again.
    pub monitored: bool,
    pub what: What,
}

/// Files that were found gone all at once, waiting for someone to say whether they are.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Losses {
    pub at: i64,
    pub files: usize,
    pub titles: Vec<(i64, String)>,
}

impl Losses {
    pub fn say(&self) -> String {
        let some = self.titles.iter().take(3).map(|t| t.1.as_str()).collect::<Vec<_>>().join(", ");
        let rest = self.titles.len().saturating_sub(3);
        format!(
            "{} files of {} {} were gone all at once: {some}{}. Nothing has been forgotten or is downloaded again until you say so",
            self.files,
            self.titles.len(),
            if self.titles.len() == 1 { "title" } else { "titles" },
            if rest > 0 { format!(" and {rest} more") } else { String::new() }
        )
    }
}

/// Everything restoring came to.
#[derive(Default, Serialize)]
pub struct Restored {
    pub restored: usize,
    pub names: Vec<String>,
    pub problems: Vec<String>,
}

/// The name of one press of a button. Two are never the same, nor out of order.
pub fn new_batch() -> i64 {
    static LAST: AtomicI64 = AtomicI64::new(0);
    let ms = chrono::Utc::now().timestamp_millis();
    LAST.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |last| Some(ms.max(last + 1))).map_or(ms, |last| ms.max(last + 1))
}

/// The text of a title in a list.
fn named(t: &Title) -> String {
    if t.year > 0 { format!("{} ({})", t.title, t.year) } else { t.title.clone() }
}

fn insert(c: &rusqlite::Connection, g: &Gone) -> rusqlite::Result<i64> {
    c.execute(
        "INSERT INTO recycled(batch, ts, why, title_id, name, kept, size, monitored, data) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![g.batch, g.ts, g.why, g.title_id, g.name, g.kept, g.size as i64, g.monitored, serde_json::to_string(&g.what).unwrap_or_default()],
    )?;
    Ok(c.last_insert_rowid())
}

/// Put a row back under the number it had, or a new one if that has been given away since.
fn free_id(c: &rusqlite::Connection, table: &str, id: i64) -> rusqlite::Result<Option<i64>> {
    let taken: bool = c.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id = ?1)"), [id], |r| r.get(0))?;
    Ok((id > 0 && !taken).then_some(id))
}

impl Db {
    fn gone(&self, batch: Option<i64>) -> Result<Vec<Gone>> {
        self.with(|c| {
            let mut s = c.prepare("SELECT id, batch, ts, why, title_id, name, kept, size, monitored, data FROM recycled WHERE (?1 IS NULL OR batch = ?1) ORDER BY batch DESC, id")?;
            let rows = s.query_map([batch], |r| {
                let data: String = r.get(9)?;
                Ok(serde_json::from_str(&data).ok().map(|what| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4), r.get(5), r.get(6), r.get::<_, i64>(7), r.get(8), what)))
            })?;
            let mut out = vec![];
            for row in rows {
                let Some((id, batch, ts, why, title_id, name, kept, size, monitored, what)) = row? else { continue };
                out.push(Gone { id: id?, batch: batch?, ts: ts?, why: why?, title_id: title_id?, name: name?, kept: kept?, size: size? as u64, monitored: monitored?, what });
            }
            Ok(out)
        })
    }

    pub fn gone_add(&self, g: &Gone) -> Result<i64> {
        self.with(|c| insert(c, g))
    }

    fn gone_forget(&self, id: i64) -> Result<()> {
        self.with(|c| c.execute("DELETE FROM recycled WHERE id = ?1", [id]))?;
        Ok(())
    }
}

/// Note a library file as replaced, within the transaction that takes it off the record.
pub(crate) fn note_replaced(tx: &rusqlite::Transaction, batch: i64, file_id: i64, kept: &str, subtitles: Vec<(String, String)>) -> Result<()> {
    let row: Option<(i64, String)> = tx.query_row("SELECT title_id, data FROM files WHERE id = ?1", [file_id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let Some((title_id, data)) = row else { return Ok(()) };
    let mut file: MediaFile = serde_json::from_str(&data)?;
    (file.id, file.title_id) = (file_id, title_id);
    let title: Title = serde_json::from_str(&tx.query_row("SELECT data FROM titles WHERE id = ?1", [title_id], |r| r.get::<_, String>(0))?)?;
    let episodes: Vec<(u32, u32)> = tx.prepare("SELECT season, episode FROM episodes WHERE file_id = ?1 ORDER BY season, episode")?.query_map([file_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let g = Gone { id: 0, batch, ts: now(), why: "replaced".into(), title_id: Some(title_id), name: with_episodes(&title, &episodes), kept: kept.into(), size: file.size, monitored: false, what: What::File { file: Box::new(file), episodes, subtitles } };
    insert(tx, &g)?;
    Ok(())
}

fn with_episodes(t: &Title, episodes: &[(u32, u32)]) -> String {
    match episodes {
        [] => named(t),
        [(s, e)] => format!("{} S{s:02}E{e:02}", t.title),
        [(s, e), .., (_, last)] => format!("{} S{s:02}E{e:02} to E{last:02}", t.title),
    }
}

impl App {
    /// Why this title's files may not go: someone has protected it.
    pub fn protected(&self, t: &Title) -> Option<String> {
        t.protected.then(|| format!("{} is protected. Take the protection off on its page first", t.title))
    }

    /// Whether so many titles going at once is worth being sure of.
    pub fn is_many(&self, titles: usize) -> bool {
        let all = self.db.with(|c| c.query_row("SELECT COUNT(*) FROM titles", [], |r| r.get::<_, i64>(0))).unwrap_or(0) as usize;
        titles > MANY || (titles > 1 && all >= SHARE && titles * SHARE > all)
    }

    /// Whether an assistant may delete these too, on top of what assistants have deleted in the
    /// last day; and if so, that they have. What is more than a slip of the tongue is for a
    /// person to do.
    pub fn assistant_may_delete(&self, what: &[String]) -> Result<()> {
        static ONE: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
        let _one = ONE.lock();
        let mut done: Vec<(i64, String)> = self.db.get_setting(BY_ASSISTANTS);
        done.retain(|d| d.0 > now() - 86400);
        let before = done.len();
        for w in what {
            if !done.iter().any(|d| &d.1 == w) {
                done.push((now(), w.clone()));
            }
        }
        if self.is_many(done.len()) {
            bail!("that would make {} titles deleted or removed by assistants within a day ({before} so far), which is more than an assistant may do. A person can do it in the web app, under Library or Activity, Space", done.len());
        }
        self.db.set_setting(BY_ASSISTANTS, &done)
    }

    /// Move a library file to the recycle folder and take it off the record, as part of `batch`.
    pub fn delete_file_in(&self, file_id: i64, batch: i64) -> Result<()> {
        let file = self.db.file(file_id)?.ok_or_else(|| anyhow!("no such file"))?;
        let title = self.db.title(file.title_id)?.ok_or_else(|| anyhow!("no such title"))?;
        // A compact version is Spool's own, wherever the title itself is kept.
        if file.compact_of.is_some() {
            return self.delete_compact(file_id);
        }
        if let Some(why) = self.protected(&title).or_else(|| self.title_locked(&title)) {
            bail!(why);
        }
        if file.base.is_some() {
            bail!("this copy of {} is on another location, where Spool changes nothing", title.title);
        }
        let abs = Path::new(&title.path).join(&file.rel_path);
        // The record of its files is not to be believed over a share that has gone.
        self.folder_there(&title.path).map_err(|why| anyhow!(why))?;
        if abs.exists() {
            let kept = self.recycle_path(&title, &abs);
            let episodes: Vec<(u32, u32)> = self.db.episodes(title.id)?.iter().filter(|e| e.file_id == Some(file_id)).map(|e| (e.season, e.episode)).collect();
            // Written down first: a Spool stopped in the middle leaves a line that leads
            // nowhere, and never a file nobody knows of.
            let mut gone = Gone { id: 0, batch, ts: now(), why: "deleted".into(), title_id: Some(title.id), name: with_episodes(&title, &episodes), kept: kept.to_string_lossy().into(), size: file.size, monitored: false, what: What::File { file: Box::new(file.clone()), episodes: episodes.clone(), subtitles: vec![] } };
            gone.id = self.db.gone_add(&gone)?;
            if let Err(e) = self.file_move(&abs, &kept) {
                let _ = self.db.gone_forget(gone.id);
                return Err(e);
            }
            let subtitles = self.recycle_subtitles(&title, &file);
            gone.what = What::File { file: Box::new(file.clone()), episodes, subtitles };
            self.db.with(|c| c.execute("UPDATE recycled SET data = ?2 WHERE id = ?1", params![gone.id, serde_json::to_string(&gone.what).unwrap_or_default()]))?;
            // Leave no empty folder behind for Plex to show.
            if let Some(parent) = abs.parent() {
                let _ = std::fs::remove_dir(parent);
                if title.kind == Kind::Series {
                    let _ = std::fs::remove_dir(&title.path);
                }
            }
        }
        // Its compact versions go with it.
        self.drop_compacts_of(file_id);
        self.db.with(|c| c.execute("DELETE FROM files WHERE id = ?1", [file_id]))?;
        self.db.add_history(Some(title.id), "file_deleted", json!({"path": abs.to_string_lossy()}))?;
        self.emit(Event::Title { id: title.id });
        Ok(())
    }

    /// Move the subtitles beside a file to the recycle folder: where each was in the title's
    /// folder, and where it is now.
    pub(crate) fn recycle_subtitles(&self, title: &Title, file: &MediaFile) -> Vec<(String, String)> {
        let mut moved = vec![];
        for s in &file.subtitles {
            let at = Path::new(&title.path).join(&s.rel_path);
            if !at.exists() {
                continue;
            }
            let kept = self.recycle_path(title, &at);
            match self.file_move(&at, &kept) {
                Ok(()) => moved.push((s.rel_path.clone(), kept.to_string_lossy().to_string())),
                Err(e) => tracing::warn!(file = %at.display(), error = %format!("{e:#}"), "a subtitle could not be moved to the recycle folder, and stays where it was"),
            }
        }
        moved
    }

    /// Delete a title's own files and stop monitoring it, so that Spool does not fetch it
    /// again. The number of files, and their size.
    pub async fn free_title(&self, id: i64, batch: i64) -> Result<(usize, u64)> {
        let mut t = self.db.title(id)?.ok_or_else(|| anyhow!("no such title"))?;
        let gone = self.delete_files_of(&t, batch).await?;
        if t.monitored {
            self.db.with(|c| c.execute("UPDATE recycled SET monitored = 1 WHERE batch = ?1 AND title_id = ?2", params![batch, id]))?;
            // Left monitored, Spool would only fetch it again.
            t = self.db.title(id)?.unwrap_or(t);
            t.monitored = false;
            self.db.save_title(&mut t)?;
        }
        self.emit(Event::Title { id });
        Ok(gone)
    }

    /// Take a title out of the library, with its files or leaving them where they are.
    pub async fn remove_title(&self, id: i64, delete_files: bool, batch: i64) -> Result<(usize, u64)> {
        let t = self.db.title(id)?.ok_or_else(|| anyhow!("no such title"))?;
        if let Some(why) = self.protected(&t) {
            bail!(why);
        }
        let gone = if delete_files { self.delete_files_of(&t, batch).await? } else { self.stop_downloads(id).await.map(|_| (0, 0))? };
        let title = self.db.title(id)?.unwrap_or(t);
        let what = What::Title { episodes: self.db.episodes(id)?, files: self.db.files(id)?, title: Box::new(title.clone()) };
        let row = Gone { id: 0, batch, ts: now(), why: "removed".into(), title_id: Some(id), name: named(&title), kept: String::new(), size: 0, monitored: false, what };
        self.db.gone_add(&row)?;
        self.db.delete_title(id)?;
        self.emit(Event::Title { id });
        Ok(gone)
    }

    async fn stop_downloads(&self, id: i64) -> Result<()> {
        for a in self.db.title_acquisitions(id)?.into_iter().filter(|a| a.state.is_active()) {
            self.cancel_acquisition(a.id, false).await?;
        }
        Ok(())
    }

    async fn delete_files_of(&self, t: &Title, batch: i64) -> Result<(usize, u64)> {
        // Asked before anything is stopped or moved, so that a title goes whole or not at all.
        if let Some(why) = self.protected(t) {
            bail!(why);
        }
        self.stop_downloads(t.id).await?;
        // Its own files. A copy kept on another location stays where it is.
        let files: Vec<MediaFile> = self.db.files(t.id)?.into_iter().filter(|f| f.base.is_none()).collect();
        let app = self.clone();
        tokio::task::spawn_blocking(move || {
            let mut sum = (0, 0);
            for f in &files {
                // A compact version may have gone with the file it was made from.
                if app.db.file(f.id)?.is_some() {
                    app.delete_file_in(f.id, batch)?;
                }
                sum = (sum.0 + 1, sum.1 + f.size);
            }
            Ok(sum)
        })
        .await?
    }

    /// Everything that can be put back, newest first, one row for what went together.
    pub fn recently_deleted(&self) -> Result<Vec<Value>> {
        let until = crate::settings::fixed::RECYCLE_DAYS * 86400;
        let mut out: Vec<Value> = vec![];
        let all = self.db.gone(None)?;
        for group in all.chunk_by(|a, b| a.batch == b.batch) {
            let first = &group[0];
            let mut names: Vec<&str> = group.iter().map(|g| g.name.as_str()).collect();
            names.sort();
            names.dedup();
            let files = group.iter().filter(|g| !g.kept.is_empty()).count();
            let away = group.iter().find(|g| !g.kept.is_empty()).is_some_and(|g| !Path::new(&g.kept).exists());
            out.push(json!({
                "batch": first.batch, "at": first.ts, "until": first.ts + until,
                "why": if group.iter().any(|g| g.why == "removed") { "removed" } else { &first.why },
                "kind": match &first.what { What::Subtitle { .. } => "subtitle", What::Book { .. } => "book", _ => "title" },
                "title_id": first.title_id, "names": names.iter().take(6).collect::<Vec<_>>(), "more": names.len().saturating_sub(6),
                "files": files, "bytes": group.iter().map(|g| g.size).sum::<u64>(), "away": away,
            }));
        }
        Ok(out)
    }

    /// Put back what went in one batch. What cannot be is left as it is, and says why.
    /// Moves files: not to be called from a task that must not wait.
    pub fn restore_batch(&self, batch: i64) -> Result<Restored> {
        static ONE: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
        let _one = ONE.lock();
        let mut rows = self.db.gone(Some(batch))?;
        if rows.is_empty() {
            bail!("there is nothing left of that to put back");
        }
        // Titles first, for their files to go into.
        rows.sort_by_key(|g| !matches!(g.what, What::Title { .. }));
        let mut titles: HashMap<i64, i64> = HashMap::new();
        let mut out = Restored::default();
        for g in rows {
            let id = g.title_id.map(|t| *titles.get(&t).unwrap_or(&t));
            let done = match &g.what {
                What::Title { title, episodes, files } => self.restore_title(title, episodes, files).map(|now| {
                    titles.insert(title.id, now);
                }),
                What::File { file, episodes, subtitles } => self.restore_file(&g, id.unwrap_or(0), file, episodes, subtitles),
                What::Subtitle { subtitle, video } => self.restore_subtitle(&g, id.unwrap_or(0), subtitle, video),
                What::Book { book } => self.restore_book(&g, book),
            };
            match done {
                Ok(()) => {
                    self.db.gone_forget(g.id)?;
                    out.restored += 1;
                    if !out.names.contains(&g.name) {
                        out.names.push(g.name);
                    }
                }
                Err(e) => out.problems.push(format!("{}: {e:#}", g.name)),
            }
        }
        self.emit(Event::Title { id: 0 });
        Ok(out)
    }

    fn restore_title(&self, t: &Title, episodes: &[Episode], files: &[MediaFile]) -> Result<i64> {
        // Added again since, it is that one its files belong to now.
        let again = self.db.title(t.id)?.filter(|x| x.kind == t.kind && x.title == t.title && x.year == t.year);
        let again = match again {
            Some(x) => Some(x),
            None if t.tmdb_id.is_some() || t.tvdb_id.is_some() => self.db.find_title(t.kind, t.tmdb_id, t.tvdb_id)?,
            None => None,
        };
        if let Some(x) = again {
            return Ok(x.id);
        }
        self.db.tx(|tx| {
            let mut t = t.clone();
            let data = |t: &Title| serde_json::to_string(t);
            tx.execute(
                "INSERT INTO titles(id, kind, title, year, monitored, profile_id, path, tmdb_id, tvdb_id, tvmaze_id, imdb_id, data) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                params![free_id(tx, "titles", t.id)?, t.kind.as_str(), t.title, t.year, t.monitored, t.profile_id, t.path, t.tmdb_id, t.tvdb_id, t.tvmaze_id, t.imdb_id, data(&t)?],
            )?;
            t.id = tx.last_insert_rowid();
            tx.execute("UPDATE titles SET data = ?2 WHERE id = ?1", params![t.id, data(&t)?])?;
            // The originals before what was made from them.
            let mut numbers: HashMap<i64, i64> = HashMap::new();
            let mut files: Vec<MediaFile> = files.to_vec();
            files.sort_by_key(|f| f.compact_of.is_some());
            for mut f in files {
                f.title_id = t.id;
                f.compact_of = f.compact_of.map(|from| *numbers.get(&from).unwrap_or(&from));
                tx.execute("INSERT INTO files(id, title_id, rel_path, size, data) VALUES (?1,?2,?3,?4,?5)", params![free_id(tx, "files", f.id)?, t.id, f.rel_path, f.size as i64, serde_json::to_string(&f)?])?;
                numbers.insert(f.id, tx.last_insert_rowid());
            }
            for e in episodes {
                let mut e = e.clone();
                (e.title_id, e.file_id) = (t.id, e.file_id.and_then(|f| numbers.get(&f).copied()));
                tx.execute(
                    "INSERT INTO episodes(id, title_id, season, episode, air_date, monitored, file_id, data) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![free_id(tx, "episodes", e.id)?, t.id, e.season, e.episode, e.air_date, e.monitored, e.file_id, serde_json::to_string(&e)?],
                )?;
            }
            Ok(t.id)
        })
    }

    /// The title something is put back into, held so that nothing is filed into it meanwhile.
    fn title_to_restore(&self, id: i64) -> Result<(Title, tokio::sync::OwnedMutexGuard<()>)> {
        let turn = self.title_imports.lock().entry(id).or_default().clone();
        let held = turn.blocking_lock_owned();
        let title = self.db.title(id)?.ok_or_else(|| anyhow!("its title is not in the library any more; put that back first"))?;
        if let Some(why) = self.title_locked(&title) {
            bail!(why);
        }
        self.folder_there(&title.path).map_err(|why| anyhow!(why))?;
        Ok((title, held))
    }

    fn restore_file(&self, g: &Gone, title_id: i64, file: &MediaFile, episodes: &[(u32, u32)], subtitles: &[(String, String)]) -> Result<()> {
        let (mut title, _held) = self.title_to_restore(title_id)?;
        let (kept, to) = (Path::new(&g.kept), Path::new(&title.path).join(&file.rel_path));
        if !kept.exists() {
            bail!("it is not in the recycle folder any more, or its disk is away");
        }
        // What has its place now goes to the recycle folder in its turn.
        let listed = self.db.episodes(title.id)?;
        let mine: Vec<&Episode> = listed.iter().filter(|e| episodes.contains(&(e.season, e.episode))).collect();
        let there: Vec<i64> = match title.kind {
            Kind::Movie if file.extra => vec![],
            Kind::Movie => self.db.files(title.id)?.iter().filter(|f| !f.extra && f.base.is_none() && f.compact_of.is_none()).map(|f| f.id).collect(),
            Kind::Series => mine.iter().filter_map(|e| e.file_id).collect(),
        };
        let swapped = new_batch();
        for id in there {
            // One file may be two episodes.
            if self.db.file(id)?.is_some_and(|f| f.base.is_none()) {
                self.delete_file_in(id, swapped).context("what is there now could not be put aside")?;
            }
        }
        self.file_move(kept, &to)?;
        let mut file = file.clone();
        file.title_id = title.id;
        for (rel, kept) in subtitles {
            if let Err(e) = self.file_move(Path::new(kept), &Path::new(&title.path).join(rel)) {
                tracing::warn!(file = %rel, error = %format!("{e:#}"), "a subtitle could not be put back");
                file.subtitles.retain(|s| &s.rel_path != rel);
            }
        }
        self.db.tx(|tx| {
            // A look through the folder may have come upon it in between.
            tx.execute("DELETE FROM files WHERE title_id = ?1 AND rel_path = ?2", params![title.id, file.rel_path])?;
            tx.execute("INSERT INTO files(id, title_id, rel_path, size, data) VALUES (?1,?2,?3,?4,?5)", params![free_id(tx, "files", file.id)?, title.id, file.rel_path, file.size as i64, serde_json::to_string(&file)?])?;
            let id = tx.last_insert_rowid();
            for e in &mine {
                tx.execute("UPDATE episodes SET file_id = ?2 WHERE id = ?1", params![e.id, id])?;
            }
            Ok(())
        })?;
        if g.monitored && !title.monitored {
            title.monitored = true;
            self.db.save_title(&mut title)?;
        }
        self.db.add_history(Some(title.id), "restored", json!({"path": to.to_string_lossy()}))?;
        self.emit(Event::Title { id: title.id });
        Ok(())
    }

    fn restore_subtitle(&self, g: &Gone, title_id: i64, s: &Sidecar, video: &str) -> Result<()> {
        let (title, _held) = self.title_to_restore(title_id)?;
        let mut file = self.db.files(title.id)?.into_iter().find(|f| f.base.is_none() && f.rel_path == video).ok_or_else(|| anyhow!("the video it is for is not there any more"))?;
        self.file_move(Path::new(&g.kept), &Path::new(&title.path).join(&s.rel_path))?;
        file.subtitles.retain(|x| x.rel_path != s.rel_path);
        file.subtitles.push(s.clone());
        self.db.save_file(&file)?;
        self.emit(Event::Title { id: title.id });
        Ok(())
    }

    fn restore_book(&self, g: &Gone, book: &Book) -> Result<()> {
        if !Path::new(&g.kept).exists() {
            bail!("it is not in the recycle folder any more");
        }
        // Still listed, or listed again: it is given this file, and the one it has goes aside.
        if let Some(mut have) = self.db.books()?.into_iter().find(|b| b.key() == book.key()) {
            let rev = have.rev;
            self.recycle_book_file(&have, "replaced")?;
            crate::import::move_file(Path::new(&g.kept), &self.books.files_dir().join(&book.file))?;
            (have.file, have.state) = (book.file.clone(), book.state);
            if !self.db.save_book_if(&mut have, rev)? {
                crate::import::move_file(&self.books.files_dir().join(&book.file), Path::new(&g.kept))?;
                bail!("the book is being worked on. Try again in a moment");
            }
            return Ok(());
        }
        crate::import::move_file(Path::new(&g.kept), &self.books.files_dir().join(&book.file))?;
        self.db.with(|c| {
            c.execute("INSERT INTO books(id, key, state, added_at, data) VALUES (?1,?2,?3,?4,?5)", params![free_id(c, "books", book.id)?, book.key(), book.state.as_str(), book.added_at, serde_json::to_string(book).unwrap_or_default()])
        })?;
        Ok(())
    }

    /// Move the file Spool keeps of a book to the recycle folder: the batch to put it back by.
    pub(crate) fn recycle_book_file(&self, b: &Book, why: &str) -> Result<Option<i64>> {
        let at = self.books.files_dir().join(&b.file);
        if b.file.is_empty() || !at.exists() {
            return Ok(None);
        }
        let kept = self.own_recycle().join(chrono::Local::now().format("%Y%m%d").to_string()).join(crate::import::recycled_name(&at));
        let size = std::fs::metadata(&at).map_or(0, |m| m.len());
        crate::import::move_file(&at, &kept)?;
        let batch = new_batch();
        self.db.gone_add(&Gone { id: 0, batch, ts: now(), why: why.into(), title_id: None, name: b.title.clone(), kept: kept.to_string_lossy().into(), size, monitored: false, what: What::Book { book: Box::new(b.clone()) } })?;
        Ok(Some(batch))
    }

    /// Where what is kept in Spool's own folder waits, as library files do on their own disks.
    pub(crate) fn own_recycle(&self) -> PathBuf {
        self.data_dir.join("recycle")
    }

    /// Forget what has been emptied out of the recycle folders, and titles removed too long ago.
    pub(crate) fn forget_recycled(&self, emptied: &[PathBuf]) -> Result<()> {
        let old = now() - crate::settings::fixed::RECYCLE_DAYS * 86400;
        for g in self.db.gone(None)? {
            let went = if g.kept.is_empty() { g.ts < old } else { emptied.iter().any(|d| Path::new(&g.kept).starts_with(d)) };
            if went {
                self.db.gone_forget(g.id)?;
            }
        }
        Ok(())
    }

    // ---------------------------------------------------------------- much gone at once

    /// The files found gone all at once that nobody has said anything about yet.
    pub fn losses(&self) -> Option<Losses> {
        Some(self.db.get_setting::<Losses>(LOSSES)).filter(|l| l.at > 0)
    }

    pub(crate) fn is_a_loss(files: usize, titles: usize) -> bool {
        files > LOST_FILES || titles > LOST_TITLES
    }

    pub(crate) fn note_losses(&self, found: Option<Losses>) -> Result<()> {
        let said = found.as_ref().map(|l| format!("{}. Health has more.", l.say()));
        self.db.set_setting(LOSSES, &found.unwrap_or_default())?;
        if self.db.set_standing_attention("losses", said.as_deref(), json!({}))? {
            self.emit(Event::Attention);
        }
        Ok(())
    }

    /// Someone has said that the files found gone are gone: those titles are looked through
    /// again, and what is not there is taken off the record.
    pub async fn accept_losses(&self) -> Result<crate::catalog::ScanReport> {
        let mut report = crate::catalog::ScanReport::default();
        for (id, name) in self.losses().unwrap_or_default().titles {
            if let Err(e) = self.scan_title(id, &mut report).await {
                tracing::warn!(title = %name, error = %format!("{e:#}"), "its folder could not be looked through; nothing is concluded about it");
                report.put_off.push(name);
            }
        }
        self.note_losses(None)?;
        self.emit(Event::Title { id: 0 });
        Ok(report)
    }
}
