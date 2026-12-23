//! The places the library lives.
//!
//! There is always a main one: the two library folders in the general settings, on the volume
//! named there. Further locations can be added beside it, each with its own folders, and each
//! either managed (Spool may put files there, replace and delete them) or only read (Spool
//! lists what is there and plays it, and changes nothing).
//!
//! A title belongs to whichever location's folders hold its own folder. A location that cannot
//! be reached takes its titles offline: they stay in the library, are not searched for, and
//! nothing about them is concluded from files that cannot be seen.

use crate::app::{is_mount_point, App, Event};
use crate::models::{Kind, Title};
use crate::settings::Location;
use std::path::Path;

impl Location {
    pub fn root(&self, kind: Kind) -> &str {
        match kind {
            Kind::Movie => &self.movie_root,
            Kind::Series => &self.series_root,
        }
    }

    /// How deep inside this location a folder is: the length of the library folder holding it.
    pub(crate) fn holds(&self, path: &str) -> Option<usize> {
        [&self.movie_root, &self.series_root, &self.video_root].into_iter().filter(|r| !r.is_empty() && Path::new(path).starts_with(r)).map(|r| r.len()).max()
    }

    /// The folders it has.
    pub(crate) fn roots(&self) -> Vec<&String> {
        [&self.movie_root, &self.series_root, &self.music_root, &self.audiobook_root, &self.video_root].into_iter().filter(|r| !r.is_empty()).collect()
    }
}

/// How long a location that was there may take to answer before it counts as gone.
const SILENT_IS_GONE: std::time::Duration = std::time::Duration::from_secs(90);

/// What a location said when it was looked at.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Answer {
    There,
    Gone,
    /// It did not say in time: a share that is busy, or one that has gone and is being waited on.
    Slow,
}

/// Whether a location counts as there, from what it said, whether it was there before, and
/// how long it has not answered.
fn counts_as_there(answer: Answer, was: bool, silent: std::time::Duration) -> bool {
    match answer {
        Answer::There => true,
        Answer::Gone => false,
        Answer::Slow => was && silent < SILENT_IS_GONE,
    }
}

/// A file Spool keeps in each library folder it may change. A share or a disk that has gone
/// leaves an empty folder where it was mounted, which looks like a library with nothing in it;
/// with this gone too, Spool knows better than to believe it, or to write there.
pub const MARK: &str = ".spool-library";

/// Folders that have been given their mark, by path.
const MARKED: &str = "library_marks";

impl App {
    /// Whether a library folder is itself, and not the empty place where it is mounted: Ok(None)
    /// when it is, else why it is not. It has its mark, or something of the library in it. One
    /// Spool may change is given its mark once it is known to be itself.
    fn root_missing(&self, root: &str, manage: bool) -> std::io::Result<Option<String>> {
        let dir = Path::new(root);
        let mut anything = false;
        for e in std::fs::read_dir(dir)? {
            if !e?.file_name().to_string_lossy().starts_with('.') {
                anything = true;
                break;
            }
        }
        let mark = dir.join(MARK);
        let marked: Vec<String> = self.db.get_setting(MARKED);
        let was = marked.iter().any(|m| m == root);
        if mark.try_exists()? {
            if !was {
                self.keep_mark(root);
            }
            return Ok(None);
        }
        if was || !anything {
            let known = self.db.folders_with_files(root).map_err(std::io::Error::other)?;
            if !known.iter().any(|t| Path::new(t).is_dir()) {
                if was {
                    return Ok(Some(format!("{root} is there, but it is not the folder Spool knows: its {MARK} file and the titles in it are missing. Its disk or share is most likely not connected")));
                }
                if !known.is_empty() {
                    return Ok(Some(format!("{root} is empty, though titles are kept in it. Its disk or share is most likely not connected")));
                }
            }
        }
        if manage {
            self.mark_root(root);
        }
        Ok(None)
    }

    fn keep_mark(&self, root: &str) {
        // One at a time: two folders are looked at at once.
        static KEEPING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = KEEPING.lock().unwrap_or_else(|e| e.into_inner());
        let mut marked: Vec<String> = self.db.get_setting(MARKED);
        if !marked.iter().any(|m| m == root) {
            marked.push(root.to_string());
            let _ = self.db.set_setting(MARKED, &marked);
        }
    }

    /// Put Spool's mark in a folder. One it may not write in goes without.
    fn mark_root(&self, root: &str) -> bool {
        let at = Path::new(root).join(MARK);
        let made = std::fs::OpenOptions::new().write(true).create_new(true).open(&at).and_then(|mut f| std::io::Write::write_all(&mut f, b"Spool keeps this file here to tell this folder from the empty one left when its disk or share is not connected.\nLeave it where it is.\n"));
        let there = made.is_ok() || at.is_file();
        if there {
            self.keep_mark(root);
        }
        there
    }

    /// Take a location's folders as they are now for the library, when someone says they are:
    /// a new disk where the old one was, say.
    pub fn trust_location(&self, l: &Location) -> Result<(), String> {
        for root in l.roots().into_iter().filter(|r| Path::new(r.as_str()).is_dir()) {
            if !self.mark_root(root) {
                return Err(crate::app::folder_problem(root).unwrap_or_else(|| format!("Spool could not write in {root}")));
            }
        }
        self.check_location(l);
        Ok(())
    }

    /// Whether the library folder a title is in is there at this moment, looked at now and not
    /// as last found: asked before anything is written into it, and before a file not seen in
    /// it is taken to be gone. Err says why not.
    pub fn folder_there(&self, path: &str) -> Result<(), String> {
        for l in self.locations() {
            let holding = l.roots().into_iter().filter(|r| Path::new(path).starts_with(r)).max_by_key(|r| r.len());
            let Some(root) = holding else { continue };
            if !l.volume.is_empty() && !is_mount_point(Path::new(&l.volume)) {
                return Err(format!("{} is not mounted", l.volume));
            }
            return match self.root_missing(root, l.manage) {
                Ok(None) => Ok(()),
                Ok(Some(why)) => Err(why),
                Err(e) => Err(format!("{root} cannot be read ({e})")),
            };
        }
        Ok(())
    }

    /// Is the location there to be read, and if not, why? A network share that has gone away
    /// can keep a caller waiting, so this only ever runs on a thread of its own.
    fn look_at_location(&self, l: &Location) -> (Answer, String) {
        let failed = |at: &str, e: std::io::Error| match e.kind() {
            std::io::ErrorKind::TimedOut => (Answer::Slow, format!("{at} does not answer")),
            std::io::ErrorKind::NotFound => (Answer::Gone, format!("{at} is not there. Its disk or share is not connected, or it was renamed")),
            _ => (Answer::Gone, format!("{at} cannot be read ({e})")),
        };
        if !l.volume.is_empty() {
            if !is_mount_point(Path::new(&l.volume)) {
                return (Answer::Gone, format!("{} is not mounted", l.volume));
            }
            if let Err(e) = std::fs::read_dir(&l.volume).and_then(|mut d| d.next().transpose()) {
                return failed(&l.volume, e);
            }
        }
        // Films and series decide whether a location is there; music and audiobook folders do only
        // when they are all there is. One that cannot be read is found out when it is scanned.
        let mut roots: Vec<&String> = [&l.movie_root, &l.series_root].into_iter().filter(|r| !r.is_empty()).collect();
        if roots.is_empty() {
            roots = l.roots();
        }
        // The main location is there from the start, before it has been given any folder.
        if roots.is_empty() && l.id != 0 {
            return (Answer::Gone, "it has no folders".into());
        }
        for root in roots {
            match self.root_missing(root, l.manage) {
                Ok(None) => {}
                Ok(Some(why)) => return (Answer::Gone, why),
                Err(e) => return failed(root, e),
            }
        }
        (Answer::There, String::new())
    }
}

/// Every location with whether it can be reached, as of one moment.
pub struct Placement(pub Vec<(Location, bool)>);

impl Placement {
    pub fn of(&self, path: &str) -> Option<&(Location, bool)> {
        if path.is_empty() {
            return None;
        }
        self.0.iter().filter_map(|p| p.0.holds(path).map(|depth| (depth, p))).max_by_key(|(depth, _)| *depth).map(|(_, p)| p)
    }

    /// The location whose music folder holds a path.
    pub fn music_of(&self, path: &str) -> Option<&(Location, bool)> {
        self.0.iter().filter(|p| !p.0.music_root.is_empty() && !path.is_empty() && Path::new(path).starts_with(&p.0.music_root)).max_by_key(|p| p.0.music_root.len())
    }

    fn main_online(&self) -> bool {
        self.0.first().is_some_and(|p| p.1)
    }

    /// Whether this title's files can be read right now. A title somewhere no location covers
    /// is taken to be on the main volume, as every title was before there were locations.
    pub fn online(&self, t: &Title) -> bool {
        self.online_at(&t.path)
    }

    /// Whether the location a folder is on can be reached.
    pub fn online_at(&self, path: &str) -> bool {
        self.of(path).map(|p| p.1).unwrap_or_else(|| self.main_online())
    }

    /// Whether any of a title's files can be reached: in its own folder or a copy's.
    pub fn playable(&self, t: &Title) -> bool {
        self.online(t) || t.also.iter().any(|f| self.online_at(f))
    }

    /// Whether Spool leaves this title's files as they are.
    pub fn read_only(&self, t: &Title) -> bool {
        self.of(&t.path).is_some_and(|p| !p.0.manage)
    }

    /// Why Spool may not change this title's files now, in words for the user; None when it may.
    pub fn locked(&self, t: &Title) -> Option<String> {
        match self.of(&t.path) {
            Some((l, _)) if !l.manage => Some(format!("{} is on {}, which Spool only reads", t.title, l.name)),
            Some((l, false)) if l.id != 0 => Some(format!("{} is on {}, which cannot be reached right now", t.title, l.name)),
            Some((_, true)) => None,
            _ if self.main_online() => None,
            _ => Some("the media volume is not mounted".into()),
        }
    }

    /// Where a title with no folder yet will be put.
    pub fn for_new(&self, kind: Kind, wanted: u32) -> Option<&Location> {
        let fits = |p: &&(Location, bool)| p.0.manage && p.1 && !p.0.root(kind).is_empty();
        self.0.iter().find(|p| p.0.id == wanted && wanted != 0 && fits(p)).or_else(|| self.0.first()).map(|p| &p.0)
    }
}

/// Whether a folder can be listed, waiting only a few seconds to find out: a share that has
/// gone can otherwise keep whoever asks waiting for minutes.
pub fn listable(dir: &Path) -> bool {
    let dir = dir.to_path_buf();
    crate::upkeep::within(std::time::Duration::from_secs(4), move || std::fs::read_dir(&dir).is_ok()).unwrap_or(false)
}

impl App {
    /// Every location, the main one first.
    pub fn locations(&self) -> Vec<Location> {
        let g = self.settings.general();
        let mut all = vec![g.main()];
        all.extend(g.locations.into_iter().filter(|l| l.id != 0));
        all
    }

    pub fn placement(&self) -> Placement {
        Placement(self.locations().into_iter().map(|l| { let on = self.location_online(&l); (l, on) }).collect())
    }

    /// Whether a location can be reached, as last found. The first time it is asked about, it
    /// is looked at there and then.
    pub fn location_online(&self, l: &Location) -> bool {
        if l.id == 0 {
            return self.volume_ok();
        }
        self.location_heard(l)
    }

    /// What a location last said, or says now if it has not been asked.
    pub(crate) fn location_heard(&self, l: &Location) -> bool {
        let known = self.location_state.lock().get(&l.id).copied();
        // One that has been silent too long is gone, whether or not it has been looked at since.
        if known == Some(true) && self.location_slow.lock().get(&l.id).is_some_and(|since| since.elapsed() >= SILENT_IS_GONE) {
            return self.heard(l, Answer::Slow);
        }
        known.unwrap_or_else(|| self.check_location(l))
    }

    /// Look at a location now, waiting a few seconds at most for an answer. One that has not
    /// been reached yet counts as away until it answers. One that was reached and is slow to
    /// answer is busy, which a NAS reading and writing films for a while is, and still counts
    /// as there, until it has said nothing for a minute and a half or said it is gone.
    pub fn check_location(&self, l: &Location) -> bool {
        if !self.location_checking.lock().insert(l.id) {
            // Still waiting on the last look.
            return self.heard(l, Answer::Slow);
        }
        let (app, loc) = (self.clone(), l.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (answer, why) = app.look_at_location(&loc);
            app.location_why.lock().insert(loc.id, why);
            app.location_checking.lock().remove(&loc.id);
            let _ = tx.send(app.heard(&loc, answer));
        });
        rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap_or_else(|_| self.heard(l, Answer::Slow))
    }

    /// Take in what a location said, and say whether it counts as there.
    fn heard(&self, l: &Location, answer: Answer) -> bool {
        let was = self.location_state.lock().get(&l.id).copied() == Some(true);
        let silent = match answer {
            Answer::Slow => self.location_slow.lock().entry(l.id).or_insert_with(std::time::Instant::now).elapsed(),
            _ => {
                self.location_slow.lock().remove(&l.id);
                Default::default()
            }
        };
        let ok = counts_as_there(answer, was, silent);
        // Busy is not news: it stays as it was.
        if !(answer == Answer::Slow && ok) {
            self.note_location(l, ok);
        }
        ok
    }

    fn note_location(&self, l: &Location, ok: bool) {
        let before = self.location_state.lock().insert(l.id, ok);
        if before == Some(ok) {
            return;
        }
        match (before, ok) {
            (_, true) => tracing::info!(location = %l.name, "the location can be reached"),
            (_, false) => tracing::warn!(location = %l.name, "the location cannot be reached; its titles are offline"),
        }
        // What waits for the main one is seen to by whoever watches it, with the downloads.
        if l.id == 0 {
            return;
        }
        self.location_changes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if before.is_some() {
            self.emit(Event::Locations);
            if ok {
                // Imports that were waiting for it can go ahead.
                if let Err(e) = self.recover() {
                    tracing::warn!(error = %e, "could not finish interrupted imports");
                }
            }
        }
    }

    /// Look at every location again, and forget those that are no longer set up.
    pub fn watch_locations(&self) {
        let all = self.locations();
        self.location_state.lock().retain(|id, _| all.iter().any(|l| l.id == *id));
        for l in &all {
            // Asking for a disk macOS has not allowed Spool to read yet would only wait.
            if cfg!(target_os = "macos") && l.id == 0 && !l.volume.is_empty() && self.volume_access.load(std::sync::atomic::Ordering::Relaxed) != 2 {
                continue;
            }
            self.check_location(l);
        }
    }

    pub fn title_online(&self, t: &Title) -> bool {
        self.placement().online(t)
    }

    /// Why Spool may not change this title's files now; None when it may.
    pub fn title_locked(&self, t: &Title) -> Option<String> {
        if self.moving(t.id) {
            return Some(format!("{} is being moved to another location", t.title));
        }
        self.placement().locked(t)
    }

    /// Check the locations as someone has edited them, and give new ones their ids. The first
    /// with id 0 is the main one, always managed and never without a name; any other with id 0
    /// is new. A main location is made when there is none. Refused when two overlap.
    pub fn tidy_locations(&self, list: Vec<Location>) -> Result<Vec<Location>, String> {
        let saved = self.settings.general();
        let mut next: u32 = self.db.get_setting::<u32>("location_seq").max(saved.locations.iter().map(|l| l.id).max().unwrap_or(0));
        let clean = |s: &str| {
            let s = s.trim();
            if s.len() > 1 { s.trim_end_matches('/').to_string() } else { s.to_string() }
        };
        let mut out: Vec<Location> = vec![];
        for mut l in list {
            l.name = l.name.trim().to_string();
            (l.movie_root, l.series_root, l.music_root, l.audiobook_root, l.video_root, l.volume) = (clean(&l.movie_root), clean(&l.series_root), clean(&l.music_root), clean(&l.audiobook_root), clean(&l.video_root), clean(&l.volume));
            let main = l.id == 0 && !out.iter().any(|o| o.id == 0);
            if main {
                l.manage = true;
                if l.name.is_empty() {
                    l.name = "Library".into();
                }
            } else if l.name.is_empty() {
                return Err("every location needs a name".into());
            } else if l.movie_root.is_empty() && l.series_root.is_empty() && l.music_root.is_empty() && l.audiobook_root.is_empty() && l.video_root.is_empty() {
                return Err(format!("{} needs a folder for films, television, music or videos", l.name));
            }
            if [&l.movie_root, &l.series_root, &l.music_root, &l.audiobook_root, &l.video_root, &l.volume].into_iter().any(|p| !p.is_empty() && !p.starts_with('/')) {
                return Err(format!("the folders of {} must be full paths, starting with /", l.name));
            }
            if !main && (l.id == 0 || out.iter().any(|o| o.id == l.id)) {
                next += 1;
                l.id = next;
            }
            out.push(l);
        }
        if !out.iter().any(|l| l.id == 0) {
            out.insert(0, Location::main());
        }
        // The main one first, as everything that lists them expects.
        out.sort_by_key(|l| l.id != 0);
        // A folder inside another location's folder would leave its titles belonging to both.
        for (i, a) in out.iter().enumerate() {
            for b in out.iter().skip(i + 1) {
                let roots = |l: &Location| [l.movie_root.clone(), l.series_root.clone(), l.music_root.clone(), l.audiobook_root.clone(), l.video_root.clone()].into_iter().filter(|r| !r.is_empty()).collect::<Vec<_>>();
                if roots(a).iter().any(|x| roots(b).iter().any(|y| Path::new(x).starts_with(y) || Path::new(y).starts_with(x))) {
                    return Err(format!("{} and {} share a folder; each location needs folders of its own", a.name, b.name));
                }
            }
        }
        self.db.set_setting("location_seq", &next).map_err(|e| e.to_string())?;
        Ok(out)
    }

    /// Each location as Settings and the disk page show it.
    pub fn location_report(&self) -> Vec<serde_json::Value> {
        let g = self.settings.general();
        let titles = self.db.titles(None).unwrap_or_default();
        let sizes = self.db.file_counts().unwrap_or_default();
        let places = self.placement();
        places
            .0
            .iter()
            .map(|(l, online)| {
                let mine: Vec<&Title> = titles.iter().filter(|t| places.of(&t.path).is_some_and(|p| p.0.id == l.id)).collect();
                // Asking a share that has gone away how full it is can wait a long time.
                let free = online.then(|| [&l.movie_root, &l.series_root].into_iter().find(|r| !r.is_empty()).and_then(|r| crate::app::free_space(Path::new(r)))).flatten();
                serde_json::json!({
                    "id": l.id, "name": l.name, "movie_root": l.movie_root, "series_root": l.series_root, "video_root": l.video_root, "volume": l.volume, "manage": l.manage,
                    "online": online, "free": free, "titles": mine.len(), "bytes": mine.iter().map(|t| sizes.get(&t.id).map(|s| s.1).unwrap_or(0)).sum::<u64>(),
                    "new_titles": places.for_new(Kind::Movie, g.new_titles_location).is_some_and(|n| n.id == l.id),
                    "movie_profile": l.movie_profile, "series_profile": l.series_profile,
                })
            })
            .collect()
    }

    /// What is wrong with the further locations right now, one line each.
    pub fn location_problems(&self) -> Vec<String> {
        let titles = self.db.titles(None).unwrap_or_default();
        self.placement()
            .0
            .iter()
            .filter(|(l, on)| l.id != 0 && !on)
            .map(|(l, _)| {
                let n = titles.iter().filter(|t| l.holds(&t.path).is_some()).count();
                let why = self.location_why.lock().get(&l.id).filter(|w| !w.is_empty()).map(|w| format!(": {w}")).unwrap_or_default();
                format!("{} cannot be reached{why}. {} offline until it returns.", l.name, if n == 1 { "Its one title is".into() } else { format!("Its {n} titles are") })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_location_slow_to_answer_is_busy_until_it_has_been_silent_too_long() {
        let s = Duration::from_secs;
        assert!(counts_as_there(Answer::Slow, true, s(0)), "busy, not gone");
        assert!(counts_as_there(Answer::Slow, true, s(89)));
        assert!(!counts_as_there(Answer::Slow, true, s(90)), "silent for a minute and a half, it has gone");
        assert!(!counts_as_there(Answer::Slow, false, s(0)), "one not reached yet is away until it answers");
        assert!(!counts_as_there(Answer::Gone, true, s(0)), "one that says it is gone is gone at once");
        assert!(counts_as_there(Answer::There, false, s(500)));
    }
}
