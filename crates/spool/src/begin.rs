//! Getting a new Spool going from its home page: choosing the library's folder by looking
//! through the ones there are, and bringing a library over from Radarr and Sonarr.

use crate::app::{folder_problem, free_space, App};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What a library's folders are called, by the setting each is: the name one is made with,
/// and the names one already there may have.
const KINDS: &[(&str, &str, &[&str])] = &[
    ("movie_root", "Movies", &["movies", "films", "movie", "film"]),
    ("series_root", "TV Shows", &["tv shows", "tv", "series", "shows", "television", "tvshows", "tv-shows", "tv series"]),
    ("music_root", "Music", &["music"]),
    ("audiobook_root", "Audiobooks", &["audiobooks", "audio books"]),
    ("video_root", "Videos", &["videos", "youtube"]),
    ("downloads_dir", "Downloads", &["downloads", "download", "usenet"]),
];

/// The folders in one, those that are hidden or the system's own left out.
fn folders_in(at: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(at).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with(['.', '@', '#', '$']) && n != "lost+found" && n != "System Volume Information").collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// Whether a folder is where Apple's TV or Music app keeps its own library, as `TV` in a Mac's
/// Movies folder is. Those are not for filing in.
fn is_apples(folder: &Path) -> bool {
    std::fs::read_dir(folder).into_iter().flatten().flatten().any(|e| e.path().extension().is_some_and(|x| x == "tvlibrary" || x == "musiclibrary"))
}

/// Where disks and shares usually are, to start looking from.
fn starting_places() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = vec![];
    if crate::app::in_a_container() {
        // What was shared with the container is mounted in it; the rest is its own.
        let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
        out.extend(mounts.lines().filter_map(|l| l.split(' ').nth(1)).map(|p| PathBuf::from(p.replace("\\040", " "))).filter(|p| p.is_dir() && p != Path::new("/") && !["/proc", "/sys", "/dev", "/etc", "/run", "/data"].iter().any(|s| p.starts_with(s))));
    } else {
        for parent in if cfg!(target_os = "macos") { &["/Volumes"][..] } else { &["/mnt", "/media", "/srv"][..] } {
            let at = Path::new(parent);
            // The Mac's own disk is listed among them, as a link to everything.
            out.extend(folders_in(at).into_iter().filter(|n| n != "Recovery" && !n.starts_with("com.apple.")).map(|n| at.join(n)).filter(|p| std::fs::canonicalize(p).is_ok_and(|c| c != Path::new("/"))));
        }
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_dir()) {
            out.push(home);
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Which part of a library a folder is, when it is one part and not a place for the whole: by
/// what it is called, or by what the folders in it look like.
fn part_of_one(path: &Path, inside: &[String]) -> Option<&'static str> {
    let holds_parts = KINDS.iter().any(|(_, _, names)| inside.iter().any(|i| names.contains(&i.to_lowercase().as_str()) && !is_apples(&path.join(i))));
    if holds_parts || is_apples(path) {
        return None;
    }
    let called = path.file_name()?.to_string_lossy().to_lowercase();
    if let Some((setting, ..)) = KINDS.iter().find(|(_, _, names)| names.contains(&called.as_str())) {
        return Some(setting);
    }
    // A folder of titles: most of the first few have seasons in them, or a year in their name
    // or a film inside.
    let some: Vec<&String> = inside.iter().take(12).collect();
    let (mut films, mut series) = (0, 0);
    for name in &some {
        let within = folders_in(&path.join(name));
        let season = |n: &String| {
            let n = n.to_lowercase();
            n.starts_with("season ") || n == "specials" || (n.starts_with('s') && n.len() <= 3 && n[1..].parse::<u32>().is_ok())
        };
        if within.iter().any(season) {
            series += 1;
        } else if name.trim_end().ends_with(')') && spool_core::parser::parse_movie_path(name).is_some_and(|m| m.year > 0)
            || std::fs::read_dir(path.join(name)).into_iter().flatten().flatten().any(|e| spool_core::parser::is_video_file(&e.file_name().to_string_lossy()))
        {
            films += 1;
        }
    }
    if some.len() < 2 || (films + series) * 2 <= some.len() {
        return None;
    }
    Some(if series > films { "series_root" } else { "movie_root" })
}

/// What is in a folder, for choosing one: the folders in it, how much room there is, and where
/// each part of a library would be if it were chosen, with whether Spool could use that. When
/// the folder is itself the films, say, the other parts are looked for beside it; `whole` has
/// it taken for the place of the whole library all the same. With no folder named, the places
/// to start from.
pub fn look_in(at: &str, whole: bool) -> Value {
    let at = at.trim();
    if at.is_empty() {
        return json!({"at": "", "folders": starting_places()});
    }
    let dir = if at == "/" { at } else { at.trim_end_matches('/') };
    let path = Path::new(dir);
    let inside = folders_in(path);
    let part = part_of_one(path, &inside);
    let is = part.filter(|_| !whole);
    // Where the parts are looked for, and made.
    let base = if is.is_some() { path.parent().unwrap_or(path) } else { path };
    let around = if is.is_some() { folders_in(base) } else { inside.clone() };
    let mut plan = serde_json::Map::new();
    for (setting, made, names) in KINDS {
        let there = if is == Some(*setting) { Some(path.to_path_buf()) } else { names.iter().find_map(|n| around.iter().find(|i| i.to_lowercase() == *n && !is_apples(&base.join(i)))).map(|n| base.join(n)) };
        let at = there.clone().unwrap_or_else(|| base.join(made));
        // It may be there and be one Spool may only read.
        let problem = folder_problem(&at.to_string_lossy());
        // Beside a folder that was chosen, one that is not there and cannot be made is left out.
        let left_out = is.is_some() && there.is_none() && problem.is_some();
        plan.insert(setting.to_string(), if left_out { json!({"path": null, "there": false, "problem": null}) } else { json!({"path": at, "there": there.is_some(), "problem": problem}) });
    }
    json!({
        "at": dir,
        "up": path.parent(),
        "folders": inside.iter().map(|n| path.join(n)).collect::<Vec<_>>(),
        "free": free_space(path),
        "problem": if path.is_dir() { folder_problem(dir) } else { Some(format!("{dir} is not there")) },
        "part": part,
        "is": is,
        "plan": plan,
    })
}

/// Where Radarr or Sonarr answers.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Other {
    pub url: String,
    pub key: String,
}

impl Other {
    fn given(&self) -> Option<(String, String)> {
        let url = self.url.trim().trim_end_matches('/');
        let url = if url.is_empty() || url.contains("://") { url.to_string() } else { format!("http://{url}") };
        (!url.is_empty() && !self.key.trim().is_empty()).then(|| (url, self.key.trim().to_string()))
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Bring {
    pub radarr: Other,
    pub sonarr: Other,
    /// Where a folder of theirs is for Spool, for those it could not find itself.
    pub folders: BTreeMap<String, String>,
}

/// A folder Radarr or Sonarr keeps titles in, and where the same one is for Spool.
#[derive(Clone, Debug, Serialize)]
pub struct Shelf {
    pub from: &'static str,
    pub there: String,
    /// None when none of its titles were found where they might be.
    pub here: Option<String>,
    pub titles: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct Plan {
    pub movies: usize,
    pub series: usize,
    pub shelves: Vec<Shelf>,
}

/// Of the places a folder might be, the one that holds most of the titles looked for.
fn where_it_is(titles: &[String], places: &[String]) -> Option<String> {
    let found = |p: &str| titles.iter().take(60).filter(|t| Path::new(p).join(t).is_dir()).count();
    let mut best: Option<(usize, &String)> = None;
    for p in places {
        // With nothing to look for, a folder that is there will do.
        let n = if titles.is_empty() { usize::from(Path::new(p).is_dir()) } else { found(p) };
        if n > best.map_or(0, |b| b.0) {
            best = Some((n, p));
        }
    }
    best.map(|(_, p)| p.clone())
}

impl App {
    /// What would be brought over, and where each of their folders is for Spool. They often
    /// run in containers, where the same folder has another path.
    pub async fn bring_plan(&self, b: &Bring) -> Result<Plan> {
        let (radarr, sonarr) = (b.radarr.given(), b.sonarr.given());
        if radarr.is_none() && sonarr.is_none() {
            bail!("give the address and the API key of Radarr, Sonarr or both");
        }
        let main = self.settings.general().main();
        let mut plan = Plan { movies: 0, series: 0, shelves: vec![] };
        for (from, base, list, root) in [("Radarr", &radarr, "movie", &main.movie_root), ("Sonarr", &sonarr, "series", &main.series_root)] {
            let Some(base) = base else { continue };
            let titles = self.arr(base, list).await.map_err(|e| self.why_not(from, &base.0, &e.to_string()))?;
            let titles = titles.as_array().cloned().unwrap_or_default();
            *(if from == "Radarr" { &mut plan.movies } else { &mut plan.series }) = titles.len();
            let kept = |t: &Value| t["hasFile"].as_bool().unwrap_or(false) || t["statistics"]["episodeFileCount"].as_u64().unwrap_or(0) > 0;
            for r in self.arr(base, "rootfolder").await?.as_array().into_iter().flatten() {
                let there = r["path"].as_str().unwrap_or("").trim_end_matches('/').to_string();
                let on = |t: &Value| t["path"].as_str().and_then(|p| p.strip_prefix(&there)?.strip_prefix('/').map(|n| n.trim_end_matches('/').to_string()));
                let names: Vec<String> = titles.iter().filter(|t| kept(t)).filter_map(on).collect();
                let mut places: Vec<String> = vec![];
                places.extend(b.folders.get(&there).filter(|p| !p.trim().is_empty()).map(|p| p.trim().trim_end_matches('/').to_string()));
                places.push(there.clone());
                if !root.is_empty() {
                    places.push(root.clone());
                    // The end of their path under each folder above the library: /data/media/films
                    // there may be /mnt/tank/media/films here.
                    let parts: Vec<&str> = there.split('/').filter(|p| !p.is_empty()).collect();
                    for above in Path::new(root).ancestors().skip(1).filter(|a| a.parent().is_some()) {
                        places.extend((0..parts.len()).map(|i| above.join(parts[i..].join("/")).display().to_string()));
                    }
                }
                let here = tokio::task::spawn_blocking({
                    let names = names.clone();
                    move || where_it_is(&names, &places)
                })
                .await?;
                plan.shelves.push(Shelf { from, there, here, titles: names.len() });
            }
        }
        Ok(plan)
    }

    fn why_not(&self, from: &str, url: &str, said: &str) -> anyhow::Error {
        if said.contains("HTTP 401") || said.contains("HTTP 403") {
            return anyhow::anyhow!("{from} did not take that key. It is under Settings, General in {from}");
        }
        let own = url.contains("//localhost") || url.contains("//127.");
        let hint = if own && crate::app::in_a_container() { ". Spool is in a container, where localhost is the container itself: give this machine's own address" } else { "" };
        anyhow::anyhow!("{from} did not answer at {url}: {said}{hint}")
    }

    /// Bring them over, and say what came. Nothing on disk is touched, and Spool is left
    /// paused, since they may still be looking after the same folders.
    pub async fn bring(&self, b: &Bring, plan: &Plan) -> Result<String> {
        let path_map = plan.shelves.iter().filter_map(|s| Some((s.there.clone(), s.here.clone()?))).collect();
        let had = self.db.indexers()?.len();
        let r = self.migrate(&crate::migrate::Options { radarr: b.radarr.given(), sonarr: b.sonarr.given(), path_map, ..Default::default() }).await?;
        // Downloads beside the library, when nobody has said where: filing one is then a rename.
        let g = self.settings.general();
        let main = g.main();
        if let Some(beside) = Path::new(if main.movie_root.is_empty() { &main.series_root } else { &main.movie_root }).parent().filter(|_| g.downloads_dir.is_empty()).map(|p| p.join("Downloads").display().to_string()) {
            if folder_problem(&beside).is_none() {
                self.settings.update(|g| {
                    g.downloads_dir = beside.clone();
                    Ok(())
                })?;
                self.apply_engine_config();
            }
        }
        self.health_changed();
        let keys = if self.db.indexers()?.len() > had { " Radarr and Sonarr keep their indexers' keys to themselves, so give each indexer its key under Settings, Connections." } else { "" };
        Ok(format!("Brought over {} films and {} series, with {} files.{keys}", r.movies, r.series, r.files))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_planned_from_what_is_in_it() {
        let dir = tempfile::tempdir().unwrap();
        for d in ["films", "TV", ".hidden", "@eaDir"] {
            std::fs::create_dir(dir.path().join(d)).unwrap();
        }
        let at = dir.path().display().to_string();
        let v = look_in(&format!("{at}/"), false);
        assert_eq!(v["folders"], json!([format!("{at}/films"), format!("{at}/TV")]));
        assert_eq!((&v["plan"]["movie_root"], &v["plan"]["music_root"]), (&json!({"path": format!("{at}/films"), "there": true, "problem": null}), &json!({"path": format!("{at}/Music"), "there": false, "problem": null})));
        assert!(v["problem"].is_null() && v["free"].as_u64() > Some(0));
        assert!(look_in("/no/such/place", false)["problem"].as_str().unwrap().contains("not there"));
    }

    #[test]
    fn a_folder_of_films_is_not_taken_for_a_place_to_put_one() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n).display().to_string();
        for d in ["Movies/Heat (1995)", "tv/Severance/Season 01", "tv/Dark/Season 02", "stuff/Alien (1979)", "stuff/Ran (1985)"] {
            std::fs::create_dir_all(p(d)).unwrap();
        }
        // By its name, with the series found beside it and the rest to be made there.
        let v = look_in(&p("Movies"), false);
        assert_eq!(v["is"], "movie_root");
        assert_eq!((v["plan"]["movie_root"]["path"].as_str(), v["plan"]["series_root"]["path"].as_str(), v["plan"]["downloads_dir"]["path"].as_str()), (Some(p("Movies").as_str()), Some(p("tv").as_str()), Some(p("Downloads").as_str())));
        // By what is in it.
        assert_eq!(look_in(&p("stuff"), false)["is"], "movie_root");
        assert_eq!(look_in(&p("tv"), false)["is"], "series_root");
        // Unless someone knows better, and a place that holds the parts is the whole.
        let v = look_in(&p("Movies"), true);
        assert_eq!((v["is"].is_null(), v["plan"]["movie_root"]["path"].as_str()), (true, Some(p("Movies/Movies").as_str())));
        assert!(look_in(&dir.path().display().to_string(), false)["is"].is_null());
    }

    #[test]
    fn the_tv_apps_own_folder_is_not_filed_in() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("TV/TV Library.tvlibrary")).unwrap();
        let v = look_in(&dir.path().display().to_string(), false);
        assert_eq!(v["plan"]["series_root"], json!({"path": dir.path().join("TV Shows"), "there": false, "problem": null}));
    }

    #[test]
    fn the_folder_that_holds_the_titles_is_the_one() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n).display().to_string();
        std::fs::create_dir_all(p("empty")).unwrap();
        std::fs::create_dir_all(p("films/Heat (1995)")).unwrap();
        let places = [p("missing"), p("empty"), p("films")];
        assert_eq!(where_it_is(&["Heat (1995)".into(), "Gone (2001)".into()], &places), Some(p("films")));
        assert_eq!(where_it_is(&["Nowhere (1990)".into()], &places), None);
        assert_eq!(where_it_is(&[], &places), Some(p("empty")), "nothing to look for");
    }
}
