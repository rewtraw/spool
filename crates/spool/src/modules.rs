//! Modules: parts of Spool that are built outside it and put in when a binary is made, by
//! handing them to [`crate::cli::run`]. Spool itself has none. A module can be somewhere
//! albums are looked for when the indexers have none ([`AlbumSource`]), or somewhere books
//! come from ([`BookSource`]), and can have settings and tasks of its own.
//!
//! What a module needs to be told is described by its [`Field`]s, which the web app draws and
//! Spool keeps, under `modules` in the settings, by the module's id. The settings of a module
//! a binary does not have are left as they are.

use crate::app::App;
use crate::books::{Book, Candidate};
use crate::hunt::{Followed, Hunt};
use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::Arc;

#[async_trait]
pub trait Module: Send + Sync {
    /// Names it in the settings and in the ids of its downloads ("id:7"). Never changes.
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    /// What it does, for its card in the settings.
    fn about(&self) -> &'static str {
        ""
    }
    fn fields(&self) -> Vec<Field> {
        vec![]
    }
    /// Its settings as an earlier Spool kept them, out of the settings as they were saved.
    /// Asked once, when it has none of its own.
    fn carry_over(&self, _saved: &Value) -> Map<String, Value> {
        Map::new()
    }
    /// Spool has started: open what it keeps. Called once, before anything else is.
    fn start(&self, _app: &App) {}
    /// Match its settings: called once Spool is running, and each time they are saved.
    fn sync(&self, _app: &App) {}
    /// The music library, or where it is, has changed.
    fn music_changed(&self, _app: &App) {}
    /// Spool is stopping.
    fn stop(&self) {}
    /// How it stands.
    fn standing(&self, _app: &App) -> Standing {
        Standing::default()
    }
    /// What a restart would cut short and lose, in words.
    fn busy(&self) -> Option<String> {
        None
    }
    fn tasks(&self) -> Vec<Task> {
        vec![]
    }
    /// Do one of its tasks; `asked` when someone pressed its button, not the clock.
    async fn run(&self, _app: &App, task: &str, _asked: bool) -> Result<String> {
        anyhow::bail!("unknown task {task}")
    }
    /// Whether a download is one of its own.
    fn owns(&self, job: &str) -> bool {
        job.strip_prefix(self.id()).is_some_and(|r| r.starts_with(':'))
    }
    fn albums(&self) -> Option<&dyn AlbumSource> {
        None
    }
    fn books(&self) -> Option<&dyn BookSource> {
        None
    }
}

/// A setting of a module.
#[derive(Clone, Debug, Serialize)]
pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    /// Never shown once saved.
    pub secret: bool,
    /// What it is until it is set: a string or a number.
    pub default: Value,
}

impl Field {
    pub fn text(key: &'static str, label: &'static str, hint: &'static str) -> Field {
        Field { key, label, hint, secret: false, default: json!("") }
    }
    pub fn secret(key: &'static str, label: &'static str, hint: &'static str) -> Field {
        Field { secret: true, ..Field::text(key, label, hint) }
    }
    pub fn number(key: &'static str, label: &'static str, hint: &'static str, default: u64) -> Field {
        Field { default: json!(default), ..Field::text(key, label, hint) }
    }
}

/// How a module stands, as its card shows it.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Standing {
    /// Working, or not, or neither when there is nothing to say.
    pub ok: Option<bool>,
    pub line: String,
    /// What is wrong, if something is.
    pub trouble: String,
    pub details: Vec<String>,
    /// How far something it is doing has got, 0 to 1.
    pub progress: Option<f64>,
    /// A task to offer a button for, and what the button says.
    pub action: Option<(&'static str, String)>,
}

/// Something a module does by itself.
#[derive(Clone, Debug, Serialize)]
pub struct Task {
    pub name: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub every_minutes: i64,
}

/// A file someone shares, as they describe it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileEntry {
    /// Its whole path, with backslashes.
    pub path: String,
    pub size: u64,
    pub ext: String,
    /// Kilobits a second, for lossy files.
    pub bitrate: Option<u32>,
    pub vbr: Option<bool>,
}

impl FileEntry {
    /// Its extension, lower case: from the entry, or from its name when that is left blank.
    pub fn extension(&self) -> String {
        let e = if self.ext.is_empty() { self.path.rsplit_once('.').map(|(_, e)| e).unwrap_or("") } else { &self.ext };
        e.trim_start_matches('.').to_ascii_lowercase()
    }
}

/// One person's folder: the files in it, with where each goes in a copy of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Folder {
    pub user: String,
    pub path: String,
    pub files: Vec<(FileEntry, String)>,
    pub slot_free: bool,
    pub speed: u32,
    pub queue: u32,
}

impl Folder {
    /// The last parts of its path, which say what it is: "Can\Tago Mago (1971)".
    pub fn name(&self, parts: usize) -> String {
        let p: Vec<&str> = self.path.split('\\').filter(|s| !s.is_empty()).collect();
        p[p.len().saturating_sub(parts)..].join("\\")
    }
}

/// An album to look for, and how good a copy each folder found would give: higher is better,
/// and None will not do.
pub struct Look<'a> {
    pub what: &'a str,
    pub name: &'a str,
    pub query: &'a str,
    pub grade: &'a (dyn Fn(&Folder) -> Option<i32> + Sync),
    /// Someone asked for it now.
    pub asked: bool,
}

/// What looking came to.
pub enum Looked {
    /// This folder is being downloaded: the hunt has its job and its release.
    Started(Folder),
    /// Nothing would do, in words.
    Nothing(String),
    /// Not this one's turn; it is asked again.
    NotYet(String),
}

/// Somewhere albums are looked for once the indexers have been asked.
#[async_trait]
pub trait AlbumSource: Send + Sync {
    /// Whether it can be searched now.
    fn ready(&self) -> bool;
    /// How long after looking for an album it is looked for again, in seconds.
    fn again(&self) -> i64 {
        24 * 3600
    }
    async fn look(&self, app: &App, h: &mut Hunt, look: Look<'_>) -> Looked;
    fn follow(&self, app: &App, job: &str) -> Followed;
    /// Stop a download, and clear away what it received.
    fn drop_job(&self, app: &App, job: &str);
    /// How a download stands: `got` and `size` in bytes, `done` of `files`, and a `note`.
    fn progress(&self, job: &str) -> Option<Value>;
}

/// What a book is looked for by.
pub struct Ask<'a> {
    pub title: &'a str,
    pub author: &'a str,
    pub isbns: &'a [String],
    /// Its editions in Open Library.
    pub ols: &'a [String],
    /// Language codes a file may be in. A file whose language is not known may be in any.
    pub languages: &'a [String],
}

/// A file taken as a book of its own.
pub struct Listed {
    pub file: Candidate,
    pub cover: String,
    pub description: String,
}

/// Why a source did not give a file.
pub struct Refused {
    /// The file is at fault: it is passed over from now on, unless it can be had elsewhere.
    pub file_at_fault: bool,
    pub why: String,
}

/// Somewhere books come from. Each is asked in turn for a file.
#[async_trait]
pub trait BookSource: Send + Sync {
    /// Whether it lists files to choose from, and so can say which could be a book. Without
    /// one that does, books are only got as audiobooks.
    fn lists(&self) -> bool {
        false
    }
    /// The files that could be a book, best first; None while there is no list yet.
    fn find(&self, _ask: &Ask) -> Result<Option<Vec<Candidate>>> {
        Ok(None)
    }
    /// When its list was last made: a book not in it is looked for again only in a newer one.
    fn listed_at(&self) -> i64 {
        0
    }
    /// The file with this MD5, if it is listed.
    fn file(&self, _md5: &str) -> Result<Option<Listed>> {
        Ok(None)
    }
    /// Download a file to `dest`. It need not be the very file: what comes is checked to be
    /// the book. Says where it came from.
    async fn fetch(&self, app: &App, b: &Book, c: &Candidate, dest: &Path) -> Result<String, Refused>;
}

/// The modules this Spool was built with.
#[derive(Clone, Default)]
pub struct Modules(Arc<Vec<Box<dyn Module>>>);

impl Modules {
    pub fn new(all: Vec<Box<dyn Module>>) -> Modules {
        Modules(Arc::new(all))
    }
    pub fn iter(&self) -> impl Iterator<Item = &dyn Module> {
        self.0.iter().map(|m| m.as_ref())
    }
    pub fn get(&self, id: &str) -> Option<&dyn Module> {
        self.iter().find(|m| m.id() == id)
    }
    /// The one a download belongs to; None for one of Spool's own.
    pub fn owner(&self, job: &str) -> Option<&dyn Module> {
        self.iter().find(|m| m.owns(job))
    }
    /// Where albums are looked for: one that can be searched now.
    pub fn albums(&self) -> Option<&dyn AlbumSource> {
        self.iter().filter_map(|m| m.albums()).find(|a| a.ready())
    }
    pub fn books(&self) -> impl Iterator<Item = &dyn BookSource> {
        self.iter().filter_map(|m| m.books())
    }
    /// The one that lists books' files.
    pub fn shelf(&self) -> Option<&dyn BookSource> {
        self.books().find(|b| b.lists())
    }
    /// Every setting of every module, there even before it is set, so a change can be laid
    /// over it and a browser can show it.
    pub fn fill(&self, settings: &mut Map<String, Value>) {
        for m in self.iter() {
            let mine = settings.entry(m.id()).or_insert_with(|| json!({}));
            if !mine.is_object() {
                *mine = json!({});
            }
            for f in m.fields() {
                mine.as_object_mut().expect("an object").entry(f.key).or_insert(f.default);
            }
        }
    }
    /// The paths in the settings of those that are secret.
    pub fn secrets(&self) -> Vec<[&'static str; 3]> {
        self.iter().flat_map(|m| m.fields().into_iter().filter(|f| f.secret).map(|f| ["modules", m.id(), f.key]).collect::<Vec<_>>()).collect()
    }
}

impl App {
    /// A module's settings, with what is not set as its fields say.
    pub fn module_settings(&self, id: &str) -> Value {
        let mut all = self.settings.general().modules;
        self.modules.fill(&mut all);
        all.remove(id).unwrap_or_default()
    }

    /// Give each module that has no settings of its own what an earlier Spool kept for it.
    pub(crate) fn carry_over_modules(&self) -> Result<()> {
        let Some(saved) = self.db.get_setting_checked::<Value>("general")? else { return Ok(()) };
        for m in self.modules.iter().filter(|m| saved["modules"].get(m.id()).is_none()) {
            let had = m.carry_over(&saved);
            if !had.is_empty() {
                self.settings.update(|g| {
                    g.modules.insert(m.id().into(), Value::Object(had.clone()));
                    Ok(())
                })?;
                tracing::info!(module = m.id(), "carried its settings over");
            }
        }
        Ok(())
    }

    /// What the web app is told of the modules.
    pub fn modules_report(&self) -> Value {
        json!(self.modules.iter().map(|m| json!({"id": m.id(), "name": m.name(), "about": m.about(), "fields": m.fields(), "tasks": m.tasks(), "standing": m.standing(self)})).collect::<Vec<_>>())
    }

    /// Do a module's task, noted as any task is.
    pub async fn run_module_task(&self, name: &str, asked: bool) -> Option<Result<String>> {
        let m = self.modules.iter().find(|m| m.tasks().iter().any(|t| t.name == name))?;
        Some(m.run(self, name, asked).await)
    }
}
