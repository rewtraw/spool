//! How Spool stands: each thing it depends on, whether it works, and what to do when it does
//! not. Most is read from what Spool knows already. Signing in to a provider, asking TMDB
//! whether it takes the key and asking an indexer for something are done now and then, or
//! when someone presses the button, and what came of them is kept.

use crate::app::App;
use crate::db::now;
use crate::settings::Location;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// How long what was tried is believed when it worked, and when it did not.
const TRUSTED: i64 = 6 * 3600;
const RETRIED: i64 = 600;
/// A backup is written each night; this long without one is worth saying.
const BACKUP_DAYS: i64 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Good,
    /// Worth knowing; Spool does its work all the same.
    Note,
    /// Something does not work until it is put right.
    Bad,
    /// Not given yet, and needed.
    Todo,
    /// Not used.
    Off,
}

/// What would put it right: somewhere to go, or a task to run again.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Fix {
    Go { label: &'static str, href: String },
    Run { label: &'static str, task: String },
    /// Something only a person can say, asked first.
    Ask { label: &'static str, path: String, question: String },
}

#[derive(Clone, Debug, Serialize)]
pub struct Check {
    pub id: String,
    pub area: &'static str,
    pub name: String,
    pub state: State,
    pub line: String,
    pub fix: Option<Fix>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Report {
    pub at: i64,
    pub checks: Vec<Check>,
}

impl Report {
    pub fn count(&self, state: State) -> usize {
        self.checks.iter().filter(|c| c.state == state).count()
    }
}

/// What is kept between looks.
#[derive(Default)]
pub struct Kept {
    pub report: Report,
    /// What came of trying something, by its check's id: when, and what went wrong if it did.
    tried: BTreeMap<String, (i64, Result<String, String>)>,
    tools: Option<(i64, Vec<Check>)>,
}

fn go(label: &'static str, href: impl Into<String>) -> Option<Fix> {
    Some(Fix::Go { label, href: href.into() })
}

fn check(id: impl Into<String>, area: &'static str, name: impl Into<String>, state: State, line: impl Into<String>, fix: Option<Fix>) -> Check {
    // Offered only where there is something to put right.
    let fix = fix.filter(|_| !matches!(state, State::Good | State::Off));
    Check { id: id.into(), area, name: name.into(), state, line: line.into(), fix }
}

fn size(bytes: u64) -> String {
    let gb = bytes as f64 / (1u64 << 30) as f64;
    if gb >= 1000.0 { format!("{:.1} TB", gb / 1024.0) } else { format!("{gb:.0} GB") }
}

fn many(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

const LIBRARY: &str = "Library and disks";
const GETTING: &str = "Finding and downloading";
const MACHINE: &str = "This machine";
const AROUND: &str = "Around it";

impl App {
    /// Look at everything again. It reads disks, which can be slow to answer, so it is not
    /// for a thread others wait on.
    pub fn health_look(&self) -> Report {
        let mut checks = vec![];
        self.look_at_library(&mut checks);
        self.look_at_sources(&mut checks);
        self.look_at_machine(&mut checks);
        self.look_around(&mut checks);
        let report = Report { at: now(), checks };
        self.health.lock().report = report.clone();
        report
    }

    /// The same, from a thread that must not wait on a disk; after a while without an answer,
    /// what was known before.
    pub async fn health_now(&self) -> Report {
        let app = self.clone();
        // One at a time: a disk that never answers holds up one thread, not one more each minute.
        if !self.health_looking.swap(true, Ordering::SeqCst) {
            let look = tokio::task::spawn_blocking(move || {
                // Let go of however the look ends.
                struct Done(App);
                impl Drop for Done {
                    fn drop(&mut self) {
                        self.0.health_looking.store(false, Ordering::SeqCst);
                    }
                }
                let done = Done(app);
                done.0.health_look()
            });
            if let Ok(Ok(r)) = tokio::time::timeout(Duration::from_secs(8), look).await {
                return r;
            }
        }
        self.health.lock().report.clone()
    }

    /// Something it depends on was changed: what was tried before is no longer believed.
    pub fn health_changed(&self) {
        self.health.lock().tried.clear();
        let app = self.clone();
        tokio::spawn(async move {
            app.health_try(false).await;
            app.health_now().await;
            app.emit(crate::app::Event::Attention);
        });
    }

    /// Try what can only be known by trying. `all` when someone asked: then the indexers are
    /// asked too, which counts towards what they allow in a day, and nothing is taken as known.
    pub async fn health_try(&self, all: bool) {
        let due = |id: &str| all || self.health.lock().tried.get(id).is_none_or(|(at, r)| now() - at >= if r.is_ok() { TRUSTED } else { RETRIED });
        let mut tries = tokio::task::JoinSet::new();
        // A download under way may have every connection the provider allows, and is itself
        // the proof that it works.
        let downloading = self.engine.jobs().iter().any(|j| j.speed > 0);
        for s in self.settings.servers().into_iter().filter(|s| s.enabled && !s.host.is_empty() && !downloading) {
            let id = format!("server:{}", s.id);
            if due(&id) {
                tries.spawn(async move {
                    let r = tokio::time::timeout(Duration::from_secs(20), spool_nntp::Engine::test_server(&s)).await.unwrap_or_else(|_| Err("it did not answer".into()));
                    (id, r.map(|_| "Signed in".to_string()))
                });
            }
        }
        let key = self.settings.general().tmdb_api_key;
        if !key.is_empty() && due("tmdb") {
            let app = self.clone();
            tries.spawn(async move { ("tmdb".to_string(), app.meta.key_refused(&key).await.map_or(Ok("The key works".into()), Err)) });
        }
        // One with no key, as those brought from Radarr come, has no allowance to spend and most
        // likely refuses: that is found out without being asked.
        for ix in self.db.indexers().unwrap_or_default().into_iter().filter(|i| (i.enable_rss || i.enable_search) && (all || i.api_key.is_empty())) {
            let id = format!("indexer:{}", ix.id);
            if due(&id) {
                let app = self.clone();
                tries.spawn(async move { (id, app.try_indexer(&ix).await) });
            }
        }
        if all {
            self.health.lock().tools = None;
        }
        while let Some(Ok((id, r))) = tries.join_next().await {
            self.health.lock().tried.insert(id, (now(), r));
        }
    }

    /// Ask an indexer for its newest releases, and say what it answered.
    pub async fn try_indexer(&self, ix: &crate::models::Indexer) -> Result<String, String> {
        let q = if ix.movies { crate::newznab::Query::RecentMovies } else { crate::newznab::Query::RecentTv };
        let (releases, limits) = crate::newznab::fetch(&self.http, ix, &q).await.map_err(|e| e.to_string())?;
        if let Some(l) = limits.filter(|_| ix.id != 0) {
            self.note_indexer_limits(ix.id, l);
        }
        let part = |used: Option<u32>, max: Option<u32>, what: &str| match (used, max) {
            (Some(u), Some(m)) => format!("{u} of {m} {what}"),
            (Some(u), None) => format!("{u} {what} with no limit"),
            (None, Some(m)) => format!("a limit of {m} {what}"),
            (None, None) => String::new(),
        };
        let allowance = match limits {
            Some(l) => format!(". Today it reports {}", [part(l.api_current, l.api_max, "requests"), part(l.grab_current, l.grab_max, "downloads")].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" and ")),
            None => ". It does not report a daily allowance".into(),
        };
        Ok(format!("{} recent releases returned{allowance}", releases.len()))
    }

    fn tried(&self, id: &str) -> Option<Result<String, String>> {
        self.health.lock().tried.get(id).map(|t| t.1.clone())
    }

    fn look_at_library(&self, out: &mut Vec<Check>) {
        let g = self.settings.general();
        let storage = "#/settings/storage";
        let roots = |l: &Location| [&l.movie_root, &l.series_root, &l.music_root, &l.audiobook_root, &l.video_root].into_iter().filter(|r| !r.is_empty()).cloned().collect::<Vec<_>>();
        let places = self.placement().0;
        if !places.iter().any(|(l, _)| !roots(l).is_empty()) {
            out.push(check("location:0", LIBRARY, "Library", State::Todo, "Spool has not been told where the library is.", go("Choose a folder", "#/home")));
        }
        let titles = self.db.titles(None).unwrap_or_default();
        for (l, online) in &places {
            let folders = roots(l);
            if folders.is_empty() {
                continue;
            }
            let name = if l.name.is_empty() { "Library".to_string() } else { l.name.clone() };
            let here = titles.iter().filter(|t| l.holds(&t.path).is_some()).count();
            let (state, line) = if !online {
                let why = if l.id == 0 { self.volume_problem() } else { self.location_why.lock().get(&l.id).filter(|w| !w.is_empty()).map(|w| format!("{w}. Its {} are offline until it returns.", many(here, "title"))) };
                (State::Bad, why.unwrap_or_else(|| format!("It cannot be reached. Its {} are offline until it returns.", many(here, "title"))))
            } else if let Some(gone) = folders.iter().find(|f| !Path::new(f).is_dir()) {
                (State::Bad, format!("{gone} is not there. Is its disk connected, or was it renamed?"))
            } else if let Some(why) = folders.iter().filter(|_| l.manage).find_map(|f| crate::app::folder_problem(f)) {
                (State::Bad, format!("{why}."))
            } else {
                let free = crate::app::free_space(Path::new(&folders[0])).map(|b| format!(" · {} free", size(b))).unwrap_or_default();
                (State::Good, format!("{}{free}{}", many(here, "title"), if l.manage { "" } else { " · only read" }))
            };
            // Only someone who knows can say that a folder with nothing of the library in it is right.
            let fix = if !online && line.contains(crate::locations::MARK) {
                Some(Fix::Ask { label: "It is the right folder", path: format!("/locations/{}/trust", l.id), question: format!("Is this really where {name} is now?\n\nIf its disk or share is only away, connect it instead: Spool carries on by itself. Say yes only if the folder was replaced, as by a new disk. Titles whose files are not in it will be taken to be missing when the library is next looked through.") })
            } else {
                go("See its folders", storage)
            };
            out.push(check(format!("location:{}", l.id), LIBRARY, name, state, line, fix));
        }

        // While the library's disk is away, the downloads folder on it is too, which is said above.
        if self.volume_ok() {
            let dir = self.engine.config().incomplete_dir.clone();
            let shown = if g.downloads_dir.is_empty() { dir.display().to_string() } else { g.downloads_dir.clone() };
            let free = crate::app::free_space(&dir);
            let (state, line) = if let Some(why) = (!g.downloads_dir.is_empty()).then(|| crate::app::folder_problem(&g.downloads_dir)).flatten() {
                (State::Bad, format!("{why}."))
            } else if free.is_some_and(|f| f < g.min_free_gb as u64 * (1 << 30)) {
                (State::Bad, format!("Only {} is free. No download is started until more than {} GB is.", size(free.unwrap_or(0)), g.min_free_gb))
            } else {
                (State::Good, format!("{shown}{}", free.map(|f| format!(" · {} free", size(f))).unwrap_or_default()))
            };
            let fix = if line.starts_with("Only") { go("See what can go", "#/activity/space") } else { go("Change it", storage) };
            out.push(check("downloads", LIBRARY, "Downloads folder", state, line, fix));
        }

        for r in self.remotes() {
            let seen = r.seen();
            let (state, line) = if !seen.asked {
                (State::Off, "Not asked yet.".to_string())
            } else if seen.reachable && seen.problem.is_empty() {
                (State::Good, "Answers.".into())
            } else if r.holds_library() {
                (State::Bad, format!("{}.", seen.problem.trim_end_matches('.')))
            } else {
                (State::Off, "Away. Nothing waits for it.".into())
            };
            out.push(check(format!("link:{}", r.conf.id), LIBRARY, format!("Linked: {}", r.conf.name), state, line, go("See the link", storage)));
        }
    }

    fn look_at_sources(&self, out: &mut Vec<Check>) {
        let usenet = "#/settings/connections?at=usenet";
        let servers: Vec<_> = self.settings.servers().into_iter().filter(|s| !s.host.trim().is_empty()).collect();
        if !servers.iter().any(|s| s.enabled) {
            out.push(check("usenet", GETTING, "Usenet provider", State::Todo, "Without one nothing can be downloaded.", go("Add one", if servers.is_empty() { "#/home" } else { usenet })));
        }
        for s in servers {
            let id = format!("server:{}", s.id);
            let (state, line) = match (s.enabled, self.tried(&id)) {
                (false, _) => (State::Off, "Turned off.".to_string()),
                (_, None) => (State::Good, format!("{} connections. Not tried yet.", s.connections)),
                (_, Some(Ok(_))) => (State::Good, format!("Signed in. Up to {} connections.", s.connections)),
                // It answered, and has no connection to spare just now.
                (_, Some(Err(e))) if e.to_lowercase().contains("too many") => (State::Note, format!("All its connections are in use: {e}. If nothing else uses the account, lower the number of connections.")),
                (_, Some(Err(e))) => (State::Bad, format!("{}.", e.trim_end_matches('.'))),
            };
            out.push(check(id, GETTING, if s.name.is_empty() { s.host } else { s.name }, state, line, go("Check its sign-in", usenet)));
        }

        let settings = "#/settings/connections?at=indexers";
        let indexers = self.db.indexers().unwrap_or_default();
        if !indexers.iter().any(|i| i.enable_rss || i.enable_search) {
            out.push(check("indexers", GETTING, "Indexer", State::Todo, "Without one no releases are found.", go("Add one", if indexers.is_empty() { "#/home" } else { settings })));
        }
        let budgets = self.indexer_budgets();
        let resting = self.indexer_backoff.lock().clone();
        for ix in indexers {
            let id = format!("indexer:{}", ix.id);
            let used = budgets.get(&ix.id);
            let today = used.map(|b| format!("{} searches{} and {} downloads{} today.", b.requests, if b.request_limit > 0 { format!(" of {}", b.request_limit) } else { String::new() }, b.grabs, if b.grab_limit > 0 { format!(" of {}", b.grab_limit) } else { String::new() })).unwrap_or_else(|| "Not asked yet today.".into());
            let (state, line) = if !ix.enable_rss && !ix.enable_search {
                (State::Off, "Turned off.".to_string())
            } else if let (true, Some(Err(e))) = (ix.api_key.is_empty(), self.tried(&id)) {
                (State::Bad, format!("It has no API key, and refused without one: {}. The key is on your account page there.", e.trim_end_matches('.')))
            } else if let Some((failures, _, why)) = resting.get(&ix.id) {
                let limited = why.to_lowercase().contains("limit");
                (if *failures >= 3 && !limited { State::Bad } else { State::Note }, format!("It did not answer the last {}: {}. Spool keeps trying it.", if *failures == 1 { "time".into() } else { format!("{failures} times") }, why.trim_end_matches('.')))
            } else if let Some(Err(e)) = self.tried(&id) {
                (State::Bad, format!("{}.", e.trim_end_matches('.')))
            } else if used.is_some_and(|b| b.grabs_spent()) {
                (State::Note, format!("All of today's downloads are used. {today}"))
            } else if used.is_some_and(|b| b.requests_low()) {
                (State::Note, format!("Most of today's searches are used; the rest is kept for those you start. {today}"))
            } else {
                (State::Good, today)
            };
            out.push(check(id, GETTING, ix.name, state, line, go("See its settings", settings)));
        }

        let tmdb = self.settings.general().tmdb_api_key;
        let (state, line) = match self.tried("tmdb") {
            _ if tmdb.is_empty() => (State::Todo, "Films are looked up with it, and it is free. Series need none.".to_string()),
            Some(Err(e)) => (State::Bad, format!("{}.", e.trim_end_matches('.'))),
            _ => (State::Good, "Films can be looked up.".into()),
        };
        out.push(check("tmdb", GETTING, "Film details (TMDB)", state, line, go("Give a key", if tmdb.is_empty() { "#/home" } else { "#/settings/connections?at=tmdb" })));
    }

    fn look_at_machine(&self, out: &mut Vec<Check>) {
        let known = self.health.lock().tools.clone().filter(|(at, _)| now() - at < 3600);
        let tools = known.map(|t| t.1).unwrap_or_else(|| {
            let found = self.look_for_tools();
            self.health.lock().tools = Some((now(), found.clone()));
            found
        });
        out.extend(tools);

        let newest = std::fs::read_dir(self.data_dir.join("backups")).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "db")).filter_map(|e| e.metadata().ok()?.modified().ok()).max();
        let days = newest.and_then(|t| t.elapsed().ok()).map(|d| d.as_secs() as i64 / 86400);
        let elsewhere = !self.settings.general().backup_dir.trim().is_empty();
        let (state, line) = match days {
            None => (State::Good, "The first is written the first night Spool runs.".to_string()),
            Some(d) if d >= BACKUP_DAYS => (State::Note, format!("The last was written {d} days ago; one is due each night.")),
            Some(d) => (State::Good, format!("Written {}{}", if d == 0 { "within the last day" } else { "in the last few days" }, if elsewhere { ", with a copy on another disk." } else { ", beside the database. A second place can be given under Settings, Storage." })),
        };
        out.push(check("backup", MACHINE, "Backups of the database", state, line, Some(Fix::Run { label: "Back up now", task: "housekeeping".into() })));
    }

    /// The programs Spool calls, and what cannot be done without each.
    fn look_for_tools(&self) -> Vec<Check> {
        let cfg = self.engine.config();
        let guide = "https://rewtraw.github.io/spool/guide/getting-started.html";
        let tool = |id: &str, name: &str, at: Option<std::path::PathBuf>, without: &str| match at {
            Some(p) => check(id, MACHINE, name, State::Good, p.display().to_string(), None),
            None => check(id, MACHINE, name, State::Bad, format!("Not installed. {without}"), go("How to install it", guide)),
        };
        let mut out = vec![tool("par2", "par2", spool_nntp::find_tool(&cfg.par2_path, &["par2"]), "A download with parts missing cannot be repaired.")];
        let seven = spool_nntp::find_tool(&cfg.sevenzip_path, &["7zz", "7z"]);
        // Debian's leaves RAR out, which most compressed posts are packed with.
        let rar = seven.as_ref().is_none_or(|p| std::process::Command::new(p).arg("i").output().map_or(true, |o| String::from_utf8_lossy(&o.stdout).contains("Rar")));
        let mut c = tool("7zip", "7-Zip", seven, "Compressed downloads cannot be unpacked.");
        if !rar {
            c = check("7zip", MACHINE, "7-Zip", State::Note, "This one cannot open RAR archives. Most posts need no unpacking; for the rest, install 7-Zip from 7-zip.org.", go("How to install it", guide));
        }
        out.push(c);
        out.push(tool("ffmpeg", "ffmpeg", crate::subs::ffmpeg_installed(), "Subtitles cannot be checked, nor clips made."));
        out.push(tool("ffprobe", "ffprobe", self.ffprobe_path(), "A file cannot be checked to be what its name says before it is filed."));
        out.push(match crate::videos::ytdlp::find() {
            Some(p) => check("yt-dlp", MACHINE, "yt-dlp", State::Good, p.display().to_string(), None),
            None => check("yt-dlp", MACHINE, "yt-dlp", State::Off, "Not installed. Only videos from YouTube and other sites need it.", None),
        });
        out
    }

    fn look_around(&self, out: &mut Vec<Check>) {
        let g = self.settings.general();
        let (state, line) = if g.players_enabled { (State::Good, "On, at the address Spool itself is opened at.") } else { (State::Off, "Turned off.") };
        if let Some(l) = self.losses() {
            let ask = Fix::Ask { label: "They are gone", path: "/losses/accept".into(), question: format!("Forget the {} files that were not found?\n\nIf their disk is failing or was emptied by mistake, get them back first: Spool finds them again by itself. Say yes only if you mean them to be gone. What is monitored of them is then looked for again.", l.files) };
            out.push(check("losses", LIBRARY, "Files that have gone", State::Bad, format!("{}.", l.say()), Some(ask)));
        }
        out.push(check("players", AROUND, "Players on televisions and phones", state, line, None));

        // One made before a password was asked of everyone who runs Spool.
        let accounts = self.db.accounts().unwrap_or_default();
        if accounts.iter().any(|a| !a.password.is_empty()) && !self.settings.access().open {
            for a in accounts.iter().filter(|a| a.enabled && a.manages && a.password.is_empty()) {
                out.push(check(format!("account:{}", a.id), AROUND, a.name.clone(), State::Note, format!("{} runs Spool and has no password, so anyone on this network who knows the name can too.", a.name), go("Set a password", "#/settings/people")));
            }
        }

        for m in self.modules.iter() {
            let s = m.standing(self);
            let (state, line) = if !s.trouble.is_empty() { (State::Note, s.trouble) } else if s.line.is_empty() { (State::Off, "Used when it is needed.".into()) } else { (State::Good, s.line) };
            out.push(check(format!("module:{}", m.id()), AROUND, m.name(), state, line, go("See its settings", "#/settings/connections")));
        }

        let mut tasks: Vec<_> = self.tasks.lock().iter().map(|(n, t)| (n.clone(), t.clone())).collect();
        tasks.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, t) in tasks {
            if let Some(why) = t.last_message.strip_prefix("Failed: ").filter(|_| !t.running) {
                // The web app has the names of Spool's own; a module's are the module's to say.
                let label = self.modules.iter().flat_map(|m| m.tasks()).find(|t| t.name == name).map(|t| t.label);
                let known = label.is_some() || crate::scheduler::TASKS.contains(&name.as_str());
                out.push(check(format!("task:{name}"), AROUND, label.map_or_else(|| name.clone(), String::from), State::Note, format!("{}.", why.trim_end_matches('.')), known.then(|| Fix::Run { label: "Run it again", task: name })));
            }
        }
    }

    /// Look each minute, so that the light by the menu is right without anyone asking.
    pub(crate) fn spawn_health(&self) {
        let app = self.clone();
        tokio::spawn(async move {
            // The disks are looked at and the helpers asked first.
            tokio::time::sleep(Duration::from_secs(15)).await;
            loop {
                app.health_try(false).await;
                app.health_now().await;
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
        });
    }
}
