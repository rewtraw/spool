//! Names: comparing them, and reading what a release's name says.
//!
//! Reading a release name runs a long list of patterns and takes a millisecond or two. The
//! same names are read again every time a title's page is opened or a search is judged, so
//! what each one said is remembered.

use parking_lot::Mutex;
use spool_core::parser::{ParsedEpisodeInfo, ParsedMovieInfo};
use std::collections::HashMap;
use std::sync::LazyLock;

/// A name down to its letters and digits, in lower case: how two spellings of one name are
/// found to be the same.
pub fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// How many readings are kept before the memory is cleared and filled again.
const KEPT: usize = 40_000;

fn remembered<T: Clone>(kept: &Mutex<HashMap<String, Option<T>>>, name: &str, read: impl FnOnce() -> Option<T>) -> Option<T> {
    if let Some(known) = kept.lock().get(name) {
        return known.clone();
    }
    let fresh = read();
    let mut kept = kept.lock();
    if kept.len() >= KEPT {
        kept.clear();
    }
    kept.insert(name.to_string(), fresh.clone());
    fresh
}

/// What a release's name says, read as an episode's.
pub fn episode(name: &str) -> Option<ParsedEpisodeInfo> {
    static KEPT: LazyLock<Mutex<HashMap<String, Option<ParsedEpisodeInfo>>>> = LazyLock::new(Default::default);
    remembered(&KEPT, name, || spool_core::parser::parse_episode_title(name))
}

/// A number at the end of a series' own title read as its season: "Blue.Submarine.No.6.E01"
/// is episode 1 of Blue Submarine No. 6, not season 6 of Blue Submarine No.
pub fn title_keeps_its_number(mut p: ParsedEpisodeInfo, t: &crate::models::Title) -> ParsedEpisodeInfo {
    if let [season] = p.season_numbers[..] {
        let whole = format!("{} {season}", p.series_title);
        if std::iter::once(&t.title).chain(t.alt_titles.iter()).any(|n| plain(n) == plain(&whole)) {
            p.series_title_without_year = whole.clone();
            p.series_title = whole;
            p.season_numbers = vec![1];
        }
    }
    p
}

/// A stretch of time as people say it: "hour", "3 hours", "90 minutes".
pub fn span_minutes(m: i64) -> String {
    match m {
        60 => "hour".into(),
        m if m % 60 == 0 => format!("{} hours", m / 60),
        m => format!("{m} minutes"),
    }
}

/// What a release's name says, read as a film's.
pub fn movie(name: &str) -> Option<ParsedMovieInfo> {
    static KEPT: LazyLock<Mutex<HashMap<String, Option<ParsedMovieInfo>>>> = LazyLock::new(Default::default);
    remembered(&KEPT, name, || spool_core::parser::parse_movie_title(name, false))
}

/// Words releases use of themselves, after any title they give an episode.
const RELEASE_WORDS: &[&str] = &["web", "webdl", "webrip", "bluray", "bdrip", "brrip", "hdtv", "dvdrip", "dvd", "remux", "proper", "repack", "real", "internal", "multi", "dual", "x264", "x265", "h264", "h265", "hevc", "avc", "aac", "aac20", "ddp", "dd", "ac3", "eac3", "flac", "hdr", "sdr", "uhd", "amzn", "nf", "dsnp", "hmax", "atvp", "cr", "hulu", "pcok", "itunes", "all4", "subbed", "dubbed", "complete", "extended", "uncut"];

/// The episode a name says it is by its title, when that is not the one its number says.
/// Some releases number a series in an order of their own and give each episode its title
/// after the number, "Show.S01E12.Double.Dare.1080p": the title is believed. Only a title
/// that is one episode's whole name, word for word from just after the number, is taken,
/// and only when the episode numbered says something else.
/// The words a release name gives after its "S01E02", up to where its own words begin, when
/// it gives any: the episode's title, as the release has it.
fn after_number(name: &str) -> Option<Vec<String>> {
    let words: Vec<String> = name.split(['.', ' ', '_', '-', '/']).filter(|w| !w.is_empty()).map(plain).collect();
    let at = words.iter().position(|w| numbered(w))?;
    // What follows the number at once is the release's own words, not a title.
    let ours = |w: &String| RELEASE_WORDS.contains(&w.as_str()) || w.ends_with('p') && w.len() > 1 && w[..w.len() - 1].chars().all(|c| c.is_ascii_digit());
    let after = &words[at + 1..];
    // Its own words straight after the number: no title. Otherwise all that follows, title and
    // the release's own words after it, for a caller to read as far as it needs.
    (!after.first().is_none_or(ours)).then(|| after.to_vec())
}

/// Whether a word of a name is its season and episode number: "s01e02".
fn numbered(w: &str) -> bool {
    let w = w.as_bytes();
    w.len() >= 4 && w[0] == b's' && w.iter().skip(1).take_while(|c| c.is_ascii_digit()).count() > 0 && w.contains(&b'e')
}

/// Words too common to say two titles are one: "The Greatest Robot in the World" and "The
/// Submarine Kingdom" share only "the".
const SMALL_WORDS: &[&str] = &["the", "and", "for", "with", "from", "into", "part", "its", "are", "was", "his", "her", "our", "you", "who"];

/// Of the words after a release name's number, the ones before its own words begin.
fn title_words(after: &[String]) -> Vec<String> {
    const RELEASE_WORDS: &[&str] = &["web", "webdl", "webrip", "bluray", "bdrip", "brrip", "hdtv", "dvdrip", "dvd", "remux", "x264", "x265", "h264", "h265", "hevc", "avc", "aac", "aac20", "ddp", "ac3", "eac3", "flac", "hdr", "uhd", "amzn", "nf", "dsnp", "hmax", "atvp", "all4"];
    after.iter().take_while(|w| !RELEASE_WORDS.contains(&w.as_str()) && !(w.ends_with('p') && w.len() > 1 && w[..w.len() - 1].chars().all(|c| c.is_ascii_digit()))).cloned().collect()
}

/// Whether a release's name names this episode: Some(true) when the words after its number
/// are the episode's title or share a word of it, Some(false) when they share none (another
/// show's episode, more often than not), None when it names no episode or the episode has no
/// title worth the name.
pub fn says_episode(name: &str, episode: &crate::models::Episode) -> Option<bool> {
    let said = title_words(&after_number(name)?);
    let title = plain(&episode.title);
    if title.len() < 3 || title.starts_with("episode") || title.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let theirs: Vec<String> = episode.title.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(plain).collect();
    let joined: String = said.concat();
    let shares = said.iter().any(|w| w.len() >= 3 && !SMALL_WORDS.contains(&w.as_str()) && theirs.contains(w));
    Some(joined.starts_with(&title) || shares)
}

pub fn retitled<'a>(name: &str, season: u32, number: u32, episodes: &'a [crate::models::Episode]) -> Option<&'a crate::models::Episode> {
    let after = after_number(name)?;
    // Where the release's own words begin: a word it is known to use, or one with a digit in
    // it ("1080p", "AAC2"). Before it, the episode's title as the release gives it.
    let ours = |w: &String| RELEASE_WORDS.contains(&w.as_str()) || w.chars().any(|c| c.is_ascii_digit());
    let said: String = after.iter().take_while(|w| !ours(w)).map(String::as_str).collect();
    // An episode whose title is the release's, word for word and with the release's own words
    // straight after; or, for a release that gives only the end of a long title ("Atlas
    // Forever" for "Astro Boy vs. Atlas IX: Atlas Forever"), whose title ends with it. Not one
    // whose title the release's merely begins with: "Atlas Forever" is not "Atlas".
    let exactly = |e: &crate::models::Episode| {
        let t = plain(&e.title);
        let mut joined = String::new();
        t.len() >= 3
            && after.iter().enumerate().any(|(i, w)| {
                joined.push_str(w);
                joined == t && after.get(i + 1).is_none_or(ours)
            })
    };
    let ends = |e: &crate::models::Episode| {
        let t = plain(&e.title);
        said.len() >= 6 && t.len() > said.len() && t.ends_with(&said)
    };
    let says = |e: &crate::models::Episode| exactly(e) || ends(e);
    let numbered = episodes.iter().find(|e| e.season == season && e.episode == number);
    // The episode numbered is believed when its title is the release's or shares a word with
    // it: "Monster.S01E30.Decision" is episode 30, "A Certain Decision", not episode 53,
    // whose title is "Decision" alone. Only a title that has nothing to do with the episode
    // numbered moves it.
    if numbered.is_some_and(|e| says(e) || says_episode(name, e) == Some(true)) {
        return None;
    }
    // The title word for word first; only then one that ends with it. Either must be the
    // only one.
    let only = |f: &dyn Fn(&crate::models::Episode) -> bool| {
        let mut named = episodes.iter().filter(|e| f(e));
        match (named.next(), named.next()) {
            (Some(e), None) => Some(e),
            _ => None,
        }
    };
    if episodes.iter().any(exactly) {
        return only(&exactly);
    }
    only(&ends)
}

/// A release set's name: the show's name before the episode's number and the release's own
/// words after the episode's title, which every episode of one set shares ("astro boy|1080p
/// bluray 10bit eac3 2 0 x265 ivy"). None for a name with no number or no words of its own.
pub fn set_of(name: &str) -> Option<String> {
    let words: Vec<String> = name.split(['.', ' ', '_', '-', '/']).filter(|w| !w.is_empty()).map(plain).collect();
    let at = words.iter().position(|w| numbered(w))?;
    // Its own words begin with a word releases use or a picture size ("1080p"); a number in a
    // title ("R-45", "Carolina 3") is the title's.
    let ours = |w: &String| RELEASE_WORDS.contains(&w.as_str()) || w.len() > 1 && w.ends_with('p') && w[..w.len() - 1].chars().all(|c| c.is_ascii_digit());
    let mut tail: Vec<&str> = words[at + 1..].iter().skip_while(|w| !ours(w)).map(String::as_str).collect();
    if tail.last().is_some_and(|w| ["mkv", "mp4", "avi", "m4v"].contains(w)) {
        tail.pop();
    }
    (!tail.is_empty()).then(|| format!("{}|{}", words[..at].join(" "), tail.join(" ")))
}

/// Release sets numbered in a season other than the one their episodes are in: for each, the
/// season its names give and the season it is. TVDB may hold a remake as a later season of
/// the first show, while the remake's own releases call themselves season 1: "S01E02" of the
/// 1980 Astro Boy is its S02E02. A set is taken to be numbered in another season when at
/// least two of its episodes are found by their titles at their own number in that season,
/// and more than say by their titles that they are the episode their number gives.
pub fn set_seasons<'a>(names: impl Iterator<Item = &'a str>, episodes: &[crate::models::Episode]) -> HashMap<String, (u32, u32)> {
    let mut votes: HashMap<String, (u32, HashMap<u32, usize>)> = HashMap::new();
    for name in names {
        let (Some(set), Some(p)) = (set_of(name), episode(name)) else { continue };
        let [n] = p.episode_numbers[..] else { continue };
        let own = p.season_number();
        let found = match retitled(name, own, n, episodes) {
            Some(e) if e.episode == n && e.season != own => Some(e.season),
            Some(_) => None,
            None => episodes.iter().find(|e| e.season == own && e.episode == n).filter(|e| says_episode(name, e) == Some(true)).map(|_| own),
        };
        if let Some(season) = found {
            let entry = votes.entry(set).or_insert_with(|| (own, HashMap::new()));
            if entry.0 == own {
                *entry.1.entry(season).or_default() += 1;
            }
        }
    }
    votes
        .into_iter()
        .filter_map(|(set, (own, v))| {
            let theirs = v.get(&own).copied().unwrap_or(0);
            let (&to, &n) = v.iter().filter(|(s, _)| **s != own).max_by_key(|(_, n)| **n)?;
            (n >= 2 && n > theirs).then_some((set, (own, to)))
        })
        .collect()
}

/// The episode a release is when its set is numbered in another season (`set_seasons`): the
/// same number in that season, unless its title says it is the episode its own number gives.
pub fn by_set<'a>(name: &str, season: u32, number: u32, sets: &HashMap<String, (u32, u32)>, episodes: &'a [crate::models::Episode]) -> Option<&'a crate::models::Episode> {
    let &(from, to) = sets.get(&set_of(name)?)?;
    if from != season || episodes.iter().any(|e| e.season == season && e.episode == number && says_episode(name, e) == Some(true)) {
        return None;
    }
    episodes.iter().find(|e| e.season == to && e.episode == number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_the_whole_of_one_or_the_end_of_one_not_its_beginning() {
        let ep = |s: u32, n: u32, title: &str| -> crate::models::Episode { serde_json::from_value(serde_json::json!({"title_id": 1, "season": s, "episode": n, "title": title})).unwrap() };
        let eps = [ep(1, 26, "Atlas"), ep(1, 43, "His Highness Dead Cross"), ep(2, 43, "Astro Boy vs. Atlas IX: Atlas Forever")];
        let moved = retitled("Astro.Boy.S01E43.Atlas.Forever.1080p.BluRay.10bit.EAC3.2.0.x265-iVy", 1, 43, &eps).map(|e| (e.season, e.episode));
        assert_eq!(moved, Some((2, 43)));
        assert_eq!(retitled("Astro.Boy.S01E07.Atlas.1080p.BluRay.x265-iVy", 1, 7, &eps).map(|e| e.episode), Some(26));
    }

    #[test]
    fn a_title_that_is_part_of_the_numbered_episodes_does_not_move_it() {
        let ep = |n: u32, title: &str| -> crate::models::Episode { serde_json::from_value(serde_json::json!({"title_id": 1, "season": 1, "episode": n, "title": title})).unwrap() };
        let eps = [ep(30, "A Certain Decision"), ep(53, "Decision")];
        assert!(retitled("Monster.S01E30.Decision.1080p.BluRay.DUAL.FLAC.2.0.x264-KITSUNE", 1, 30, &eps).is_none());
        assert!(retitled("Monster.S01E53.Decision.1080p.BluRay.x264-KITSUNE", 1, 53, &eps).is_none());
        // In an order of its own, with nothing of the numbered episode's title: moved.
        let eps = [ep(12, "Double Dare"), ep(14, "The Long Night")];
        assert_eq!(retitled("Show.S01E12.The.Long.Night.1080p.WEB", 1, 12, &eps).map(|e| e.episode), Some(14));
    }

    #[test]
    fn a_name_says_whether_it_is_this_episode() {
        let ep = |title: &str| -> crate::models::Episode { serde_json::from_value(serde_json::json!({"title_id": 1, "season": 1, "episode": 3, "title": title})).unwrap() };
        let murder = ep("Murder Case");
        assert_eq!(says_episode("Monster.S01E03.Murder.Case.1080p.BluRay.DUAL.FLAC.2.0.x264-KITSUNE", &murder), Some(true));
        assert_eq!(says_episode("Monster.S01E03.Doin.A.Dahmer.EAC3.5.1.1080p.WEBRip.x265-iVy", &murder), Some(false));
        assert_eq!(says_episode("Monster.S01E03.1080p.ALL4.WEB-DL.AAC2.0.H.264-FUZEER", &murder), None);
        assert_eq!(says_episode("Monster.S01E03.1080p.HEVC.x265-MeGusta", &murder), None);
        assert_eq!(says_episode("Show.S01E03.Herr.Dr.Tenma.1080p", &ep("Herr Dr. Tenma")), Some(true));
        assert_eq!(says_episode("Show.S01E03.Pilot.1080p", &ep("Episode 3")), None, "no title worth the name");
        let list = [ep("One"), crate::models::Episode { episode: 4, ..ep("The Real Me") }];
        assert_eq!(retitled("Show.S01E03.The.Real.Me.1080p.WEB.H264-GRP", 1, 3, &list).map(|e| e.episode), Some(4), "a title with a release word in it");
    }

    #[test]
    fn an_episode_named_by_its_title_is_the_one_with_that_title() {
        let ep = |season: u32, episode: u32, title: &str| -> crate::models::Episode { serde_json::from_value(serde_json::json!({"title_id": 1, "season": season, "episode": episode, "title": title})).unwrap() };
        let list = [ep(1, 12, "Trick or Treat"), ep(1, 14, "Double Dare"), ep(1, 9, "The Week at Grandma's"), ep(1, 11, "Too Much TV"), ep(2, 1, "Go")];
        let at = |name: &str, s, n| retitled(name, s, n, &list).map(|e| (e.season, e.episode));
        assert_eq!(at("The.Berenstain.Bears.2003.S01E12.Double.Dare.AAC2.0.1080p.WEBRip.x265-PoF", 1, 12), Some((1, 14)));
        assert_eq!(at("The.Berenstain.Bears.2003.S01E10.Trick.or.Treat.AAC2.0.1080p.WEBRip.x265-PoF", 1, 10), Some((1, 12)));
        assert_eq!(at("The.Berenstain.Bears.2003.S01E06.The.Week.at.Grandmas.1080p.WEBRip-PoF", 1, 6), Some((1, 9)));
        assert_eq!(at("The.Berenstain.Bears.S01E12.Trick.or.Treat.1080p", 1, 12), None, "the number and the title agree");
        assert_eq!(at("The.Berenstain.Bears.S01E12.1080p.WEBRip.x265-PoF", 1, 12), None, "no title");
        assert_eq!(at("The.Berenstain.Bears.S01E12.Double.Trouble.1080p", 1, 12), None, "only a whole title");
        assert_eq!(at("The.Berenstain.Bears.S01E12.Go.Fishing.1080p", 1, 12), None, "too short to say");
        let web = [ep(1, 12, "Trick or Treat"), ep(1, 3, "Web"), ep(1, 4, "1080p Dreams")];
        assert_eq!(retitled("Show.S01E12.WEB-DL.1080p-GRP", 1, 12, &web).map(|e| e.episode), None, "the release's own words are not a title");
        assert_eq!(retitled("Show.S01E12.1080p.Dreams.WEB-GRP", 1, 12, &web).map(|e| e.episode), None);
    }

    #[test]
    fn a_set_numbered_in_another_season_is_filed_in_it() {
        let ep = |s: u32, n: u32, title: &str| -> crate::models::Episode { serde_json::from_value(serde_json::json!({"title_id": 1, "season": s, "episode": n, "title": title})).unwrap() };
        let eps = [
            ep(1, 2, "Expedition to Mars"), ep(1, 3, "Guernica"), ep(1, 5, "Cross Island"), ep(1, 24, "The Submarine Kingdom"), ep(1, 38, "Atom Bomb"),
            ep(2, 2, "Astro Boy vs. Atlas"), ep(2, 3, "The Robot Circus"), ep(2, 5, "Astro Boy vs. Atlas II: The Resurrection"), ep(2, 24, "The Biggest Robot on Earth (Part One)"), ep(2, 38, "Anti-Proton"),
        ];
        let set = |n: u32, title: &str| format!("Astro.Boy.S01E{n:02}.{title}.1080p.BluRay.10bit.EAC3.2.0.x265-iVy");
        let names = [set(2, "Astro.Boy.vs.Atlas"), set(3, "Robot.Circus") + ".mkv", set(5, "Atlas.Lives.Again"), set(24, "The.Greatest.Robot.in.the.World.[Part.1]")];
        assert_eq!(set_of(&names[0]), set_of(&names[1]), "one set, with or without .mkv");
        assert_eq!(set_of("Astro.Boy.S01E46.Outer.Spaceport.R-45.1080p.BluRay.10bit.EAC3.2.0.x265-iVy"), set_of(&names[0]), "a number in a title is the title's");
        let sets = set_seasons(names.iter().map(String::as_str), &eps);
        assert_eq!(sets.values().next(), Some(&(1, 2)));
        let at = |name: &str| by_set(name, 1, episode(name).unwrap().episode_numbers[0], &sets, &eps).map(|e| (e.season, e.episode));
        assert_eq!(at(&names[2]), Some((2, 5)), "a title of its own translation follows its set");
        assert_eq!(at(&names[3]), Some((2, 24)), "sharing only \"the\" with the numbered episode says nothing");
        assert_eq!(at(&set(38, "The.Anti-Proton.Gun")), Some((2, 38)));
        assert_eq!(at("Astro.Boy.S01E38.1080p.BluRay.10bit.EAC3.2.0.x265-iVy"), Some((2, 38)), "no title at all");
        assert_eq!(at("Astro.Boy.S01E38.Atom.Bomb.1080p.AMZN.WEB-DL.DDP2.0.x264-AndreMor"), None, "another set");
        assert_eq!(at(&set(38, "Atom.Bomb")), None, "a title that says it is the numbered episode");
        // One title found elsewhere is not enough to move a set.
        assert!(set_seasons(names[..1].iter().map(String::as_str), &eps).is_empty());
    }

    #[test]
    fn a_name_read_twice_says_the_same_and_spellings_compare_equal() {
        let name = "Some.Show.S02E03.1080p.WEB-DL.x264-GRP";
        let (first, again) = (episode(name).unwrap(), episode(name).unwrap());
        assert_eq!((first.season_number(), &first.episode_numbers), (2, &vec![3]));
        assert_eq!(first.episode_numbers, again.episode_numbers);
        assert!(episode("").is_none() && episode("").is_none());
        assert_eq!(plain("Ghost in the Shell: Arise - Border:2"), plain("ghost in the shell arise border 2"));
    }
}
