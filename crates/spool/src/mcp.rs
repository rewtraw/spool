//! Model Context Protocol endpoint: lets an AI session look at Spool and operate it.
//!
//! Served at `/mcp` as stateless streamable HTTP (one JSON-RPC request in, one JSON answer out).
//! Every tool is a thin wrapper over the same HTTP API the web app uses, called in-process, so
//! the two cannot drift apart. Answers are cut down to what a model needs and never carry
//! indexer links, keys or tokens.

use crate::app::App;
use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const PROTOCOLS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Spool finds, downloads and files movies and TV for one household, replacing Radarr, Sonarr and SABnzbd. \
Start with `status` for the overall picture or `find_title` to get a title's id; most other tools take that id. \
Books: `find_book`, then `add_book`; `books` shows them. \
Music: `find_album`, then `want_album`; `music` shows the library and the albums wanted. \
`diagnose` answers \"why has this not downloaded\" in one call. Sizes are in GB. \
Disk space is tight: check `status` before starting large downloads. \
`make_clip` cuts a short shareable MP4 from a film or episode and gives its file path. \
`search_dialogue` finds moments across the library by what is said, by meaning as well as by words; list them for the person to choose from, then `make_clips` makes the chosen ones. \
Tools that delete files need `confirm: true` and should only be called when the person asked for that deletion.";

#[derive(Clone, Copy, PartialEq)]
enum Access {
    Read,
    Full,
}

#[derive(Clone)]
pub struct Mcp {
    app: App,
    /// The HTTP API without its sign-in layer; requests reaching it here are already authorized.
    api: Router,
}

pub fn routes(app: App, api: Router) -> Router {
    let refuse = || async { (StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, "POST")]).into_response() };
    Router::new().route("/mcp", post(handle).get(refuse).delete(refuse)).with_state(Arc::new(Mcp { app, api }))
}

fn access(app: &App, headers: &HeaderMap) -> Option<Access> {
    let g = app.settings.access();
    // Unlike the web app, this endpoint is never open: Spool makes itself a key at first start.
    let given = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")))
        .or_else(|| headers.get("x-api-key").and_then(|v| v.to_str().ok()))?
        .trim();
    if !g.api_key.is_empty() && crate::api::same(given, &g.api_key) {
        Some(Access::Full)
    } else if !g.mcp_read_key.is_empty() && crate::api::same(given, &g.mcp_read_key) {
        Some(Access::Read)
    } else {
        None
    }
}

async fn handle(State(mcp): State<Arc<Mcp>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let Some(level) = access(&mcp.app, &headers) else {
        return (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, "Bearer")], Json(json!({"error": "a Spool API key is required: Authorization: Bearer <key>"}))).into_response();
    };
    match body {
        Value::Array(batch) => {
            let mut out = vec![];
            for msg in batch {
                if let Some(r) = mcp.message(msg, level).await {
                    out.push(r);
                }
            }
            if out.is_empty() { StatusCode::ACCEPTED.into_response() } else { Json(Value::Array(out)).into_response() }
        }
        msg => match mcp.message(msg, level).await {
            Some(r) => Json(r).into_response(),
            None => StatusCode::ACCEPTED.into_response(),
        },
    }
}

struct Tool {
    name: &'static str,
    /// Changes nothing in Spool or on disk.
    read: bool,
    /// Can remove files or records.
    destructive: bool,
    description: &'static str,
    schema: fn() -> Value,
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

const TOOLS: &[Tool] = &[
    Tool { name: "status", read: true, destructive: false, description: "Overall state: whether Spool is paused, library size, free disk space, warnings, what is downloading now, and open attention items (things that failed and need a decision).", schema: || obj(json!({}), &[]) },
    Tool {
        name: "find_title",
        read: true,
        destructive: false,
        description: "Find a movie or series by name. Returns matches already in the library (with their id) and, with lookup=true, candidates from TMDB and TVmaze that could be added with add_title.",
        schema: || obj(json!({"query": {"type": "string"}, "kind": {"type": "string", "enum": ["movie", "series"], "description": "Limit to one kind. Needed for lookup; defaults to movie there."}, "lookup": {"type": "boolean", "description": "Also search TMDB (movies), or TVmaze and TMDB (series), for titles not in the library."}}), &["query"]),
    },
    Tool {
        name: "title_detail",
        read: true,
        destructive: false,
        description: "Everything about one library title: monitoring, profile, files on disk, episode coverage per season, downloads in progress, the releases Spool has considered (with the reason each was rejected), saved releases in the archive, and its Plex link.",
        schema: || obj(json!({"title_id": {"type": "integer"}, "rejected_limit": {"type": "integer", "description": "How many rejected releases to include (default 15)."}}), &["title_id"]),
    },
    Tool {
        name: "diagnose",
        read: true,
        destructive: false,
        description: "Explain why a title is missing or stuck: whether it is monitored and released, when it was last searched, why releases were rejected (grouped by reason), failed downloads with their errors, blocklisted releases, open attention items and matching log lines.",
        schema: || obj(json!({"title_id": {"type": "integer"}}), &["title_id"]),
    },
    Tool { name: "activity", read: true, destructive: false, description: "The download queue with progress and speed, followed by recently finished, failed and cancelled downloads. Each row has an acquisition_id for manage_download.", schema: || obj(json!({"limit": {"type": "integer", "description": "How many finished rows to include (default 20)."}}), &[]) },
    Tool {
        name: "logs",
        read: true,
        destructive: false,
        description: "Recent lines from Spool's log, newest last. Filter by a substring (a title, release name or job id) and/or minimum level.",
        schema: || obj(json!({"contains": {"type": "string"}, "level": {"type": "string", "enum": ["info", "warn", "error"]}, "lines": {"type": "integer", "description": "Default 60, at most 300."}}), &[]),
    },
    Tool { name: "archive", read: true, destructive: false, description: "Releases whose NZB Spool has saved, grouped by title, including titles no longer in the library. Each release has a saved_id usable with download_release and check_availability.", schema: || obj(json!({"query": {"type": "string", "description": "Filter by title or release name."}}), &[]) },
    Tool { name: "check_availability", read: true, destructive: false, description: "Ask the Usenet servers whether a saved release is still there, by sampling its articles. Downloads nothing.", schema: || obj(json!({"saved_id": {"type": "integer"}}), &["saved_id"]) },
    Tool { name: "disk_space", read: true, destructive: false, description: "Free space on each location (and which one new titles go to) and on the disk downloads unpack on, what is waiting for room, what sits in the recycle folder, and the largest titles with whether each was watched in Plex and whether it could be downloaded again from a saved release. Use it to suggest what to remove.", schema: || obj(json!({"limit": {"type": "integer", "description": "How many titles to list, largest first (default 30)."}}), &[]) },
    Tool { name: "plex_report", read: true, destructive: false, description: "Compare Plex with Spool: what Plex has that Spool does not track, and titles with files that Plex has not picked up.", schema: || obj(json!({}), &[]) },
    Tool {
        name: "add_title",
        read: false,
        destructive: false,
        description: "Add a movie or series to the library. Get tmdb_id (movies) or tvmaze_id (series) from find_title with lookup=true; a series TVmaze does not list has a tmdb_id instead. By default it is monitored and a search starts at once, which may begin a download.",
        schema: || obj(json!({"kind": {"type": "string", "enum": ["movie", "series"]}, "tmdb_id": {"type": "integer"}, "tvmaze_id": {"type": "integer"}, "monitored": {"type": "boolean", "description": "Default true."}, "search": {"type": "boolean", "description": "Search and download right away. Default true."}, "profile": {"type": "string", "description": "Quality profile name. Defaults to the library default."}}), &["kind"]),
    },
    Tool {
        name: "get_video",
        read: false,
        destructive: false,
        description: "Download a video from YouTube, X, Instagram or any other site yt-dlp reads, by its link. It is filed under its channel or account, which the library keeps as a series (a season a year, an episode a video), with the site's captions as subtitles. A link to a channel, account or playlist brings its newest videos, all of them, or none, as take says; follow keeps fetching what the channel posts.",
        schema: || obj(json!({"url": {"type": "string"}, "take": {"type": "string", "enum": ["newest", "all", "new"], "description": "For a channel, account or playlist: its ten newest videos (default), all of them, or only what it posts from now on."}, "follow": {"type": "boolean", "description": "Keep fetching what the channel posts. Default false."}, "private": {"type": "boolean", "description": "Private: never offered to players such as Infuse, nothing watched of it is kept, and it is left out of the activity and history. For a channel link, the whole channel. Default false."}}), &["url"]),
    },
    Tool { name: "videos", read: true, destructive: false, description: "Videos asked for from sites and how each stands (queued, fetching with progress, filed, or failed with why), and the channels they are filed under, with whether each is followed.", schema: || obj(json!({}), &[]) },
    Tool {
        name: "follow_channel",
        read: false,
        destructive: false,
        description: "Follow a channel (its title_id from videos) so what it posts is fetched as it is posted, or stop following it.",
        schema: || obj(json!({"title_id": {"type": "integer"}, "follow": {"type": "boolean"}}), &["title_id", "follow"]),
    },
    Tool { name: "lists", read: true, destructive: false, description: "Letterboxd lists followed: each film on one is added to the library, and so is every film put on it later.", schema: || obj(json!({}), &[]) },
    Tool {
        name: "follow_list",
        read: false,
        destructive: false,
        description: "Follow a Letterboxd list or watchlist by its link: every film on it the library lacks is added (monitored, so downloads start), and films put on it later are added as they appear. A film added from a list and later removed is not added again.",
        schema: || obj(json!({"url": {"type": "string"}, "profile": {"type": "string", "description": "Quality profile for the films it adds. Defaults to the usual movie profile."}}), &["url"]),
    },
    Tool {
        name: "update_title",
        read: false,
        destructive: false,
        description: "Change a title's monitoring or quality profile, or the monitoring of one season. Unmonitored titles are never downloaded automatically.",
        schema: || obj(json!({"title_id": {"type": "integer"}, "monitored": {"type": "boolean"}, "profile": {"type": "string", "description": "Quality profile name."}, "season": {"type": "integer", "description": "With monitored: apply to this season only."}}), &["title_id"]),
    },
    Tool {
        name: "remove_title",
        read: false,
        destructive: true,
        description: "Remove a title from the library and cancel its downloads. Files stay on disk unless delete_files is true, which also needs confirm=true. Saved releases in the archive are always kept.",
        schema: || obj(json!({"title_id": {"type": "integer"}, "delete_files": {"type": "boolean"}, "confirm": {"type": "boolean"}}), &["title_id"]),
    },
    Tool { name: "refresh_title", read: false, destructive: false, description: "Re-read a title's details and episode list from TMDB or TVmaze and rescan its folder for files added or removed outside Spool.", schema: || obj(json!({"title_id": {"type": "integer"}}), &["title_id"]) },
    Tool {
        name: "search_releases",
        read: false,
        destructive: false,
        description: "Ask the indexers (and the archive) for releases of a title and judge them. Acceptable releases are listed best first, in the order Spool would choose them: a release that can be heard in the household language (in_household_language) goes before a better one that cannot. With grab=false it only reports; with grab=true the best acceptable release starts downloading, and a search that takes long carries on after answering that it is still searching. For a series give season, or season and episode; neither means everything missing. Uses indexer request allowance.",
        schema: || obj(json!({"title_id": {"type": "integer"}, "season": {"type": "integer"}, "episode": {"type": "integer"}, "grab": {"type": "boolean", "description": "Default false."}, "smaller": {"type": "boolean", "description": "Look for smaller copies of files that are over the profile's size target, accepting equal or lower quality that fits it. With grab=true the chosen copy replaces the file on disk once imported."}, "contains": {"type": "string", "description": "Only list releases whose name contains this, ignoring case (a group, \"remux\", \"dual\"). Does not narrow what is asked or grabbed."}, "limit": {"type": "integer", "description": "How many acceptable and how many rejected releases to list (default 15, at most 100)."}}), &["title_id"]),
    },
    Tool {
        name: "download_release",
        read: false,
        destructive: false,
        description: "Download one specific release: a release_id from title_detail or search_releases (works for rejected ones too, overriding the rejection), or a saved_id from the archive. If the title already has a file, the new one replaces it once imported (the old one goes to the recycle folder), unless keep_both is true for a film.",
        schema: || obj(json!({"release_id": {"type": "integer"}, "saved_id": {"type": "integer"}, "keep_both": {"type": "boolean", "description": "Films only: keep the download beside the file already there, as another version, instead of replacing it. Default false."}}), &[]),
    },
    Tool {
        name: "manage_download",
        read: false,
        destructive: false,
        description: "Act on a download by acquisition_id: cancel; cancel_and_find_another (blocklists it and searches again); pause; resume (also overrides a free-space hold); retry_import (check it again, as after something was put right); import_anyway (import a blocked download despite the reason it was stopped, as the person asked). pause_all and resume_all act on the whole queue and need no id.",
        schema: || obj(json!({"action": {"type": "string", "enum": ["cancel", "cancel_and_find_another", "pause", "resume", "retry_import", "import_anyway", "pause_all", "resume_all"]}, "acquisition_id": {"type": "integer"}}), &["action"]),
    },
    Tool { name: "unblock_release", read: false, destructive: false, description: "Take a release off the blocklist so it can be chosen again. Blocklist ids come from diagnose.", schema: || obj(json!({"blocklist_id": {"type": "integer"}}), &["blocklist_id"]) },
    Tool { name: "dismiss_attention", read: false, destructive: false, description: "Close an attention item once it has been dealt with. Ids come from status.", schema: || obj(json!({"attention_id": {"type": "integer"}}), &["attention_id"]) },
    Tool { name: "plex_sync", read: false, destructive: false, description: "Re-read the Plex library now so the Spool-to-Plex matching and plex_report are current.", schema: || obj(json!({}), &[]) },
    Tool { name: "plex_track", read: false, destructive: false, description: "Start tracking something Plex has and Spool does not, using a rating_key from plex_report. Added unmonitored at its existing folder; nothing is moved or downloaded.", schema: || obj(json!({"rating_key": {"type": "string"}}), &["rating_key"]) },
    Tool {
        name: "run_task",
        read: false,
        destructive: false,
        description: "Start a background task: rss (read indexer feeds), backlog (search a few missing titles), refresh (update details), scan (rescan library folders), housekeeping (backup and tidy), plex (read Plex), smaller (look for smaller copies of the few titles furthest over their size target; replaces files when they arrive), subtitles (find subtitles for a few files that lack them and check each is in time with the film).",
        schema: || obj(json!({"name": {"type": "string", "enum": crate::scheduler::TASKS}}), &["name"]),
    },
    Tool { name: "books", read: true, destructive: false, description: "The books side: whether this Spool can get EPUBs (or audiobooks alone), how the sources of books stand, whether Florilegium is set up, and every book added with its state (wanted, choose, fetching, sending, have) and what it waits for.", schema: || obj(json!({}), &[]) },
    Tool {
        name: "find_book",
        read: true,
        destructive: false,
        description: "Search Open Library's catalogue for a book by title and/or author. Returns works with their ol_work id for add_book, and book_id when it is already added.",
        schema: || obj(json!({"query": {"type": "string"}}), &["query"]),
    },
    Tool {
        name: "book_detail",
        read: true,
        destructive: false,
        description: "One book: its state and note, the files listed that could be it (candidates, with md5, size and how sure the match is), the one chosen, files turned down and why, the EPUB kept, and whether Florilegium took it.",
        schema: || obj(json!({"book_id": {"type": "integer"}}), &["book_id"]),
    },
    Tool {
        name: "add_book",
        read: false,
        destructive: false,
        description: "Want a book, by Open Library work id from find_book, as an EPUB, an audiobook or both (formats; when not said, the EPUB if this Spool can get one). `books` says whether it can. The EPUB is looked for in the sources of books, checked and sent to Florilegium; the audiobook is looked for on the indexers (M4B first, then MP3) and filed in the audiobooks folder as Author/Title (Year). Adding a format to a book already added gives it that format too. A book Open Library has no work of its own for, such as one volume of a set it catalogues as one work, is added instead by the md5 of a file a source lists, and fetched as an EPUB at once.",
        schema: || obj(json!({"ol_work": {"type": "string", "description": "Such as OL45804W."}, "md5": {"type": "string", "description": "Instead of ol_work: the MD5 of a file a source lists, as a book of its own."}, "language": {"type": "string", "description": "Language code it is wanted in, such as en or grc; defaults to the first in settings."}, "formats": {"type": "array", "items": {"type": "string", "enum": ["epub", "audiobook"]}}}), &[]),
    },
    Tool {
        name: "manage_book",
        read: false,
        destructive: false,
        description: "Act on a book: choose (download the candidate with this md5, when the book waits for a choice or the person prefers another file); retry (look for it again now, forgetting files turned down); send (send the kept EPUB to Florilegium again); want_audiobook (want it as an audiobook too); search_audiobook (look for the audiobook again now); drop_audiobook (stop wanting the audiobook; what was filed stays).",
        schema: || obj(json!({"book_id": {"type": "integer"}, "action": {"type": "string", "enum": ["choose", "retry", "send", "want_audiobook", "search_audiobook", "drop_audiobook"]}, "md5": {"type": "string"}}), &["book_id", "action"]),
    },
    Tool {
        name: "remove_book",
        read: false,
        destructive: true,
        description: "Take a book out of Spool. The EPUB kept in Spool stays unless delete_file is true, which needs confirm=true. Florilegium's copy is never touched.",
        schema: || obj(json!({"book_id": {"type": "integer"}, "delete_file": {"type": "boolean"}, "confirm": {"type": "boolean"}}), &["book_id"]),
    },
    Tool { name: "music", read: true, destructive: false, description: "The music side: the music folders and how much is in them, the last read of them, and every album wanted with its state (wanted, downloading, have), the release being downloaded, and what it waits for.", schema: || obj(json!({}), &[]) },
    Tool {
        name: "find_album",
        read: true,
        destructive: false,
        description: "Search MusicBrainz for an album by artist and/or album name. When the query is an artist's name, returns that artist and their own albums and EPs (oldest first) as artist_albums; other_matches are albums found by name. Each has its mbid for want_album, whether it is already in the library, and want_id when it is already wanted.",
        schema: || obj(json!({"query": {"type": "string"}}), &["query"]),
    },
    Tool {
        name: "want_album",
        read: false,
        destructive: false,
        description: "Want an album, by MusicBrainz release group mbid from find_album. Spool searches the indexers' audio categories for FLAC, or 320k when there is none, downloads it, checks the track count against MusicBrainz, and files it in the music folder as \"Artist - Album (Year) [FLAC]\".",
        schema: || obj(json!({"mbid": {"type": "string"}}), &["mbid"]),
    },
    Tool {
        name: "manage_album",
        read: false,
        destructive: false,
        description: "Act on a wanted album: search (look for it again now); remove (stop wanting it and stop its download; files already filed stay).",
        schema: || obj(json!({"want_id": {"type": "integer"}, "action": {"type": "string", "enum": ["search", "remove"]}}), &["want_id", "action"]),
    },
    Tool {
        name: "bulk_titles",
        read: false,
        destructive: true,
        description: "Do one thing to many titles at once. Actions: monitor, unmonitor, set_profile (needs profile, a profile name; applied only to titles of that profile's kind), search (look for missing releases), find_smaller (look for smaller copies of files over the size target), refresh, delete_files (keeps the titles, unmonitored), remove (takes them out of the library; files stay unless delete_files is true). search, find_smaller and refresh run in the background one title at a time; see status for progress. Deleting files needs confirm=true. Assistants may delete or remove only a few titles a day (about ten); more is for a person to do in the web app.",
        schema: || obj(json!({"title_ids": {"type": "array", "items": {"type": "integer"}}, "action": {"type": "string", "enum": ["monitor", "unmonitor", "set_profile", "search", "find_smaller", "refresh", "delete_files", "remove"]}, "profile": {"type": "string"}, "delete_files": {"type": "boolean"}, "confirm": {"type": "boolean"}}), &["title_ids", "action"]),
    },
    Tool {
        name: "subtitles",
        read: true,
        destructive: false,
        description: "A title's subtitles, file by file: the languages inside each video, the subtitle files beside it with whether each has been checked and found in time, and which wanted languages are missing. Gives the file_id the other subtitle tools take.",
        schema: || obj(json!({"title_id": {"type": "integer"}}), &["title_id"]),
    },
    Tool {
        name: "find_subtitles",
        read: false,
        destructive: false,
        description: "Find subtitles in one language for one video file on OpenSubtitles, check each against the film and keep the first that is in time (correcting a fixed offset). Tries up to three; each uses one of the account's daily downloads. Can take a minute.",
        schema: || obj(json!({"file_id": {"type": "integer"}, "language": {"type": "string", "description": "A language code or name: en, es, french"}}), &["file_id", "language"]),
    },
    Tool {
        name: "check_subtitles",
        read: false,
        destructive: false,
        description: "Check a subtitle file beside a video against the film: in time, out by a known amount, or not for this film. With correct=true a file that is out by a known amount is rewritten in time. Can take half a minute.",
        schema: || obj(json!({"file_id": {"type": "integer"}, "path": {"type": "string", "description": "The subtitle file's path as given by the subtitles tool"}, "correct": {"type": "boolean"}}), &["file_id", "path"]),
    },
    Tool { name: "delete_title_files", read: false, destructive: true, description: "Free space by deleting all of a title's media files. The title stays in the library, unmonitored so it is not fetched again, and its saved releases stay in the archive for a later re-download. Needs confirm=true.", schema: || obj(json!({"title_id": {"type": "integer"}, "confirm": {"type": "boolean"}}), &["title_id"]) },
    Tool { name: "delete_file", read: false, destructive: true, description: "Delete one media file by file_id (from title_detail). It goes to the recycle folder, and can be put back for a week with restore_deleted. Needs confirm=true.", schema: || obj(json!({"file_id": {"type": "integer"}, "confirm": {"type": "boolean"}}), &["file_id"]) },
    Tool {
        name: "library",
        read: true,
        destructive: false,
        description: "Look through what is in the library: each title's id, name, year, kind, genres, when it was added, how much of it is here, and whether it has been watched in Plex. Narrow it by kind, genre (several comma separated, any matching, e.g. \"anime,animation\"), part of a name, added within the last days, or watched; newest first, or by name. Use it to see what someone has before suggesting more.",
        schema: || obj(json!({"kind": {"type": "string", "enum": ["movie", "series"]}, "genre": {"type": "string"}, "query": {"type": "string"}, "added_within_days": {"type": "integer", "minimum": 1}, "watched": {"type": "boolean"}, "sort": {"type": "string", "enum": ["added", "title"]}, "limit": {"type": "integer", "minimum": 1, "description": "Default 200."}}), &[]),
    },
    Tool { name: "set_file_quality", read: false, destructive: false, description: "Say what quality one media file (file_id from title_detail) really is, by a quality's name such as SDTV, DVD, WEBDL-480p, Bluray-480p, HDTV-720p or Bluray-1080p, when the one it was taken for is wrong. A file named as Spool names files is renamed to match, with its subtitles. Upgrades are judged by the new quality from then on.", schema: || obj(json!({"file_id": {"type": "integer"}, "quality": {"type": "string"}}), &["file_id", "quality"]) },
    Tool { name: "recently_deleted", read: true, destructive: false, description: "What was deleted, replaced by an upgrade or removed in the last week and can still be put back with restore_deleted, newest first. What went together is one entry.", schema: || obj(json!({}), &[]) },
    Tool { name: "restore_deleted", read: false, destructive: false, description: "Put back what was deleted, replaced or removed: files, their subtitles and titles, as they were. Takes the restore_id of an entry in recently_deleted. A file that has taken its place since goes to the recycle folder in turn.", schema: || obj(json!({"restore_id": {"type": "integer"}}), &["restore_id"]) },
    Tool { name: "health", read: true, destructive: false, description: "How everything Spool depends on stands: the library's disks, the downloads folder, linked machines, Usenet providers, indexers and their allowances, TMDB, the programs it calls, backups, players, modules and tasks that failed. Each is good, note (worth knowing), bad (does not work until put right), todo (not given yet) or off. Look here first when nothing downloads or something seems broken.", schema: || obj(json!({}), &[]) },
    Tool { name: "restart_check", read: true, destructive: false, description: "Whether Spool can be restarted or upgraded now without interrupting anything: a download being checked or unpacked, an import, a title being moved, a location being looked through, or someone playing. Downloads still coming down do not count; they resume. Ask this before restarting the service.", schema: || obj(json!({}), &[]) },
    Tool { name: "locations", read: true, destructive: false, description: "The places the library lives: the main one and any further disks or shares, each with whether it can be reached, whether Spool manages it or only reads it, how many titles are on it and how much room is free. Gives the location ids the other location tools take.", schema: || obj(json!({}), &[]) },
    Tool { name: "check_location", read: false, destructive: false, description: "Try a location out: whether each of its folders is there, can be listed, can be read and how fast, and, where Spool manages the location, can be written (a small test file is written and removed). Each failure comes with the likely cause. Use it when a location is new, offline, or behaving oddly.", schema: || obj(json!({"location_id": {"type": "integer"}}), &["location_id"]) },
    Tool {
        name: "look_through_location",
        read: false,
        destructive: false,
        description: "Look through a location for films and shows already on it and say what each folder is: sure and to add, already in the library, unclear (several candidates), or not recognised. Changes nothing on disk or in the library. Takes a minute or two for a large location; if it is still going the reply says so, and asking again gives the result.",
        schema: || obj(json!({"location_id": {"type": "integer"}}), &["location_id"]),
    },
    Tool {
        name: "add_from_location",
        read: false,
        destructive: false,
        description: "Add to the library what the last look through a location was sure of, plus any unclear folders settled in picks (each a folder path from look_through_location with the tmdb_id of the film or the tvdb_id of the series it is). Titles are recorded where they lie; no file is moved. A title already in the library without a file is pointed at the folder; one with files elsewhere gains the folder as a further copy. monitor applies only to a location Spool manages.",
        schema: || obj(json!({"location_id": {"type": "integer"}, "picks": {"type": "array", "items": {"type": "object", "properties": {"folder": {"type": "string"}, "tmdb_id": {"type": "integer"}, "tvdb_id": {"type": "integer"}}, "required": ["folder"]}}, "monitor": {"type": "boolean"}}), &["location_id"]),
    },
    Tool { name: "move_titles", read: false, destructive: false, description: "Move titles to another location that Spool manages, one at a time in the background. Each title's whole folder is copied, checked against the original, and the title pointed at the copy before the original is removed; from a location Spool only reads, the original stays as a further copy. Refused with the reason when the other location is away, only read, short of room or already has a folder of that name, or the title has a download under way.", schema: || obj(json!({"title_ids": {"type": "array", "items": {"type": "integer"}}, "location_id": {"type": "integer"}}), &["title_ids", "location_id"]) },
    Tool { name: "compact_versions", read: true, destructive: false, description: "How the library stands for compact versions, the smaller copies Spool makes of a film or episode and keeps beside the original for playing away from home: what they are made with on this machine, how many there are and their size, how many more files would gain from one and what that would take, why the rest get none, and what is being made now.", schema: || obj(json!({}), &[]) },
    Tool { name: "make_compact_versions", read: false, destructive: false, description: "Put titles in line for compact versions: a film's file, or every episode of a series that would gain from one. They are made one at a time in the background and the originals are not touched. Files that are small already, or already have one, are passed over; anything else refused comes back with the reason. Give title_ids, or everything: true for the whole library, which can be days of work: say so before starting it. With everything, count makes only that many, the biggest files first.", schema: || obj(json!({"title_ids": {"type": "array", "items": {"type": "integer"}}, "everything": {"type": "boolean"}, "count": {"type": "integer", "minimum": 1}}), &[]) },
    Tool { name: "cancel_compact_versions", read: false, destructive: false, description: "Call off compact versions that are waiting to be made; the one being made carries on. Nothing already made is removed.", schema: || obj(json!({}), &[]) },
    Tool { name: "links", read: true, destructive: false, description: "The Spools this one is linked to, such as a helper on a NAS: which locations each serves, what it allows (see, play, work), whether it answers and can be used, whether it hands films to players itself, how many downloads it is running, how much room it has for them, and what is wrong if anything is. A download running on a linked Spool has an id beginning with @.", schema: || obj(json!({}), &[]) },
    Tool { name: "cancel_moves", read: false, destructive: false, description: "Call off moves to another location. Give title_ids, or leave it out to take every waiting title out of the line. The move under way is stopped only when its title is named: what was copied so far is removed and the title stays where it was; once its copy is complete it is past stopping and finishes. `activity` shows which title is being moved and which wait.", schema: || obj(json!({"title_ids": {"type": "array", "items": {"type": "integer"}}}), &[]) },
    Tool { name: "collections", read: true, destructive: false, description: "The library's collections: a series of films, or an anime's series, films and side stories, each with its members in order of release, what each is to the story (recap, side story, alternative telling, spin-off), which has been watched, what to watch next, and the works of the same story that are not in the library with the ids to add them by.", schema: || obj(json!({}), &[]) },
    Tool { name: "add_missing_work", read: false, destructive: false, description: "Add a work that a collection lacks, monitored and searched for at once. Give the anilist_id of an anime work or the tmdb_id of a film, as collections lists them.", schema: || obj(json!({"anilist_id": {"type": "integer"}, "tmdb_id": {"type": "integer"}}), &[]) },
    Tool { name: "film_to_series", read: false, destructive: false, description: "Turn a film that is posted in episodes into the series it is listed as elsewhere: the film's entry, which must have no file, is replaced by the series with the same monitoring, and a download of the film that turned out to be an episode is filed as that episode. Use when title_detail shows in_episodes with an as_series listing.", schema: || obj(json!({"title_id": {"type": "integer"}}), &["title_id"]) },
    Tool { name: "discover", read: true, destructive: false, description: "Search for something to add, films and series together, with whether each is already in the library. Anime is also looked up on AniList, so a romanised name finds it and an OVA that is listed as a film is marked as posted in episodes, with the series to add in its place. Gives the tmdb_id or tvmaze_id that add_title takes; a series TVmaze does not list comes from TMDB, with a tmdb_id.", schema: || obj(json!({"query": {"type": "string"}}), &["query"]) },
    Tool { name: "profile_fit", read: true, destructive: false, description: "How each quality profile fits the files of the titles that use it, location by location: how many files are in a quality the profile does not allow, how many are over its size target, and how many it would replace. A profile that does not describe what is on disk is harmless while nothing is monitored and will try to change the files once something is.", schema: || obj(json!({}), &[]) },
    Tool {
        name: "make_clip",
        read: false,
        destructive: false,
        description: "Cut a clip from a film or an episode, to keep or send on: H.264 MP4 up to 1080p with stereo AAC in the household's language, HDR brought down to ordinary colour, subtitles drawn in where the soundtrack is in another language, ready to stream before it has all arrived. Waits until it is made (seconds, a minute for a long one) and gives the file's path on the machine Spool runs on. Start is written as 30m, 1h2m5s, 1:02:05 or seconds; length is up to 10 minutes, 30 seconds when not given. For a series give season and episode.",
        schema: || obj(json!({"title_id": {"type": "integer"}, "season": {"type": "integer"}, "episode": {"type": "integer"}, "start": {"type": "string", "description": "Where it starts: 30m, 1h2m5s, 1:02:05 or a number of seconds."}, "seconds": {"type": "number", "description": "How long it runs, in seconds. Default 30, at most 600."}, "name": {"type": "string", "description": "What to call it. Defaults to the title and the time."}, "subtitles": {"type": "string", "description": "on (default when it has any: always drawn in, in the household's language), auto (only when the soundtrack is not in the household's language, otherwise only forced lines such as signs), none, or a language such as french."}}), &["title_id", "start"]),
    },
    Tool {
        name: "search_dialogue",
        read: true,
        destructive: false,
        description: "Find moments across the whole library by what is said in them, from the subtitles of every film and episode. Matches the words (by their stems: awakening finds awakened) and what is meant when it is put another way (wake up finds don't fall asleep), the words as written ranked first. Several things can be looked for at once, put apart by ;. Each moment comes with what it is in, where, the lines said, the lines either side, and a clip that would hold it, ready for make_clips. Show the person the moments and let them choose before making any. Also says how much of the library can be searched yet.",
        schema: || obj(json!({"query": {"type": "string", "description": "What is said, or something like it. Put several apart with ;."}, "limit": {"type": "integer", "minimum": 1, "maximum": 200, "description": "How many moments at most. Default 30."}, "title_id": {"type": "integer", "description": "Only in this film or series."}}), &["query"]),
    },
    Tool {
        name: "make_clips",
        read: false,
        destructive: false,
        description: "Make several clips at once, such as the moments the person chose from search_dialogue: each is given as that tool's clip suggestion (title_id, episode_id, start, seconds), with a name if wanted and subtitles as for make_clip. They are made one after another in the background; clips says when each is ready. Gives each one's clip_id, or why it could not be made.",
        schema: || obj(json!({"clips": {"type": "array", "items": {"type": "object", "properties": {"title_id": {"type": "integer"}, "episode_id": {"type": "integer"}, "start": {"type": "number", "description": "Seconds from the start."}, "seconds": {"type": "number"}, "name": {"type": "string"}, "subtitles": {"type": "string"}}, "required": ["title_id", "start"]}}}), &["clips"]),
    },
    Tool { name: "clips", read: true, destructive: false, description: "The clips that have been cut, newest first: what each is from, where it starts and how long it runs, its size, whether it is ready, and its file's path on the machine Spool runs on.", schema: || obj(json!({}), &[]) },
    Tool { name: "delete_clip", read: false, destructive: true, description: "Remove a clip and its file. Needs confirm=true.", schema: || obj(json!({"clip_id": {"type": "integer"}, "confirm": {"type": "boolean"}}), &["clip_id"]) },
];

fn album_row(w: &Value) -> Value {
    json!({"want_id": w["id"], "artist": w["artist"], "title": w["title"], "year": w["year"], "state": w["state"], "note": w["note"], "tracks": w["tracks"], "release": w["release"]["title"], "folder": w["folder"], "turned_down": w["turned_down"].as_array().map(|t| t.len()).unwrap_or(0)})
}

fn book_row(b: &Value) -> Value {
    let a = &b["audio"];
    json!({"book_id": b["id"], "title": b["title"], "authors": b["authors"], "year": b["year"], "epub": if b["epub"] == false { Value::Null } else { b["state"].clone() }, "note": if b["note"] == "" { Value::Null } else { b["note"].clone() }, "audiobook": if a.is_null() { Value::Null } else { json!({"state": a["state"], "note": a["note"], "release": a["release"]["title"], "folder": a["folder"], "hours": a["seconds"].as_f64().map(|s| (s / 360.0).round() / 10.0), "chapters": a["chapters"].as_array().map(|c| c.len())}) }, "added": when(&b["added_at"])})
}

fn gb(bytes: &Value) -> Value {
    json!((bytes.as_f64().unwrap_or(0.0) / 1e9 * 10.0).round() / 10.0)
}

fn when(ts: &Value) -> Value {
    match ts.as_i64() {
        Some(t) if t > 0 => json!(chrono::DateTime::from_timestamp(t, 0).map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())),
        _ => Value::Null,
    }
}

fn quality(q: &Value) -> Value {
    let name = q["quality"].as_str().unwrap_or("unknown");
    let version = q["revision"]["version"].as_i64().unwrap_or(1);
    json!(if version > 1 { format!("{name} v{version}") } else { name.to_string() })
}

/// One judged release, without anything that identifies the indexer account.
fn release_row(d: &Value) -> Value {
    json!({
        "release_id": d["id"], "name": d["release"]["title"], "indexer": d["release"]["indexer"], "quality": quality(&d["quality"]), "size_gb": gb(&d["release"]["size"]),
        "languages": d["languages"], "in_household_language": d["speaks_wanted"], "group": d["release_group"],
        "covers": d["covers"], "accepted": d["accepted"],
        "rejected_because": d["rejections"].as_array().map(|r| r.iter().filter_map(|x| x["message"].as_str()).collect::<Vec<_>>()).unwrap_or_default(),
    })
}

fn acquisition_row(a: &Value, job: &Value, title: &Value) -> Value {
    let mut v = json!({"acquisition_id": a["id"], "title": title, "title_id": a["title_id"], "release": a["release"]["title"], "quality": quality(&a["quality"]), "state": a["state"], "size_gb": gb(&a["release"]["size"]), "updated": when(&a["updated_at"])});
    if let Some(e) = a["error"].as_str() {
        v["error"] = json!(e);
    }
    if job.is_object() {
        let (done, total) = (job["done_bytes"].as_f64().unwrap_or(0.0), job["total_bytes"].as_f64().unwrap_or(0.0));
        v["step"] = job["message"].clone();
        v["size_gb"] = gb(&job["total_bytes"]);
        v["percent"] = json!(if total > 0.0 { (done / total * 100.0).round() } else { 0.0 });
        v["speed_mb_s"] = json!((job["speed"].as_f64().unwrap_or(0.0) / 1048576.0 * 10.0).round() / 10.0);
    }
    v
}

fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for n in chars.by_ref() {
                if n.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Remove anything address-like, which is where a key could hide.
fn redact(line: &str) -> String {
    line.split(' ').map(|w| if w.contains("://") || w.to_lowercase().contains("apikey=") { "[address removed]" } else { w }).collect::<Vec<_>>().join(" ")
}

fn log_lines(path: &std::path::Path, contains: Option<&str>, level: Option<&str>, limit: usize) -> Result<Vec<String>, String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).map_err(|e| format!("the log at {} could not be read: {e}", path.display()))?;
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    // The tail is enough; a filter that needs older history is better answered by title_detail.
    let window = 4 << 20;
    f.seek(SeekFrom::Start(len.saturating_sub(window))).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf);
    let needle = contains.map(str::to_lowercase);
    let levels: &[&str] = match level {
        Some("error") => &[" ERROR "],
        Some("warn") => &[" WARN ", " ERROR "],
        _ => &[],
    };
    let mut lines: Vec<String> = text
        .lines()
        .skip(if len > window { 1 } else { 0 })
        .map(strip_ansi)
        .filter(|l| levels.is_empty() || levels.iter().any(|lv| l.contains(lv)))
        .filter(|l| needle.as_ref().is_none_or(|n| l.to_lowercase().contains(n)))
        .map(|l| redact(&l))
        .collect();
    let start = lines.len().saturating_sub(limit);
    Ok(lines.split_off(start))
}

impl Mcp {
    async fn message(&self, msg: Value, level: Access) -> Option<Value> {
        let id = msg.get("id").cloned();
        let method = msg["method"].as_str().unwrap_or("");
        let result: Result<Value, (i64, String)> = match method {
            "initialize" => {
                let asked = msg["params"]["protocolVersion"].as_str().unwrap_or("");
                let version = if PROTOCOLS.contains(&asked) { asked } else { PROTOCOLS[0] };
                Ok(json!({"protocolVersion": version, "capabilities": {"tools": {"listChanged": false}}, "serverInfo": {"name": "spool", "title": "Spool", "version": env!("CARGO_PKG_VERSION")}, "instructions": INSTRUCTIONS}))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": TOOLS.iter().filter(|t| level == Access::Full || t.read).map(|t| json!({
                "name": t.name, "description": t.description, "inputSchema": (t.schema)(),
                "annotations": {"readOnlyHint": t.read, "destructiveHint": t.destructive, "openWorldHint": false},
            })).collect::<Vec<_>>()})),
            "tools/call" => {
                let name = msg["params"]["name"].as_str().unwrap_or("");
                let args = msg["params"].get("arguments").cloned().unwrap_or_else(|| json!({}));
                match TOOLS.iter().find(|t| t.name == name) {
                    None => Err((-32602, format!("unknown tool: {name}"))),
                    Some(t) if !t.read && level != Access::Full => Ok(tool_text(&json!("this key is read-only; that tool needs the full-access key"), true)),
                    Some(t) => {
                        tracing::info!(tool = t.name, "mcp call");
                        Ok(match self.tool(t.name, &args).await {
                            Ok(v) => tool_text(&v, false),
                            Err(e) => tool_text(&json!(e), true),
                        })
                    }
                }
            }
            m if m.starts_with("notifications/") => return None,
            other => Err((-32601, format!("method not found: {other}"))),
        };
        // A message without an id is a notification and gets no answer.
        let id = id?;
        Some(match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err((code, message)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
        })
    }

    /// Call the HTTP API in-process.
    async fn api(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value, String> {
        let mut req = Request::builder().method(method).uri(path);
        let payload = match &body {
            Some(b) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                Body::from(b.to_string())
            }
            None => Body::empty(),
        };
        let resp = self.api.clone().oneshot(req.body(payload).map_err(|e| e.to_string())?).await.map_err(|e| e.to_string())?;
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 64 << 20).await.map_err(|e| e.to_string())?;
        let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if status.is_success() {
            Ok(v)
        } else {
            Err(v["error"].as_str().map(str::to_string).unwrap_or_else(|| format!("Spool answered HTTP {}", status.as_u16())))
        }
    }

    /// An assistant that has misunderstood does only so much in a day.
    fn may_delete(&self, what: Vec<String>) -> Result<(), String> {
        self.app.assistant_may_delete(&what).map_err(|e| e.to_string())
    }

    async fn get(&self, path: &str) -> Result<Value, String> {
        self.api(Method::GET, path, None).await
    }

    async fn post(&self, path: &str, body: Value) -> Result<Value, String> {
        self.api(Method::POST, path, Some(body)).await
    }

    fn clip_row(&self, c: &crate::clips::Clip) -> Value {
        json!({
            "clip_id": c.id, "name": c.name, "from": c.from, "starts_at": crate::clips::clock(c.start), "seconds": (c.seconds * 10.0).round() / 10.0, "state": c.state,
            "error": if c.error.is_empty() { Value::Null } else { json!(c.error) }, "size_mb": (c.size as f64 / 1e5).round() / 10.0, "size": format!("{}x{}", c.width, c.height),
            "subtitles": if c.subtitles_shown.is_empty() { Value::Null } else { json!(c.subtitles_shown) },
            "said": c.said.as_ref().map(|lines| lines.iter().map(|l| format!("{} {}", crate::clips::clock(l.at), l.text)).collect::<Vec<_>>()),
            "file": if c.state == "ready" { json!(self.app.clip_video(c.id)) } else { Value::Null }, "made": when(&json!(c.created_at)),
        })
    }

    fn profile_id(&self, name: &str, kind: &str) -> Result<i64, String> {
        let want = if kind == "movie" { "movie" } else { "tv" };
        let all = self.app.db.profiles().map_err(|e| e.to_string())?;
        all.iter()
            .find(|p| p.kind == want && p.name.eq_ignore_ascii_case(name))
            .map(|p| p.id)
            .ok_or_else(|| format!("no {kind} profile is called {name:?}; there are: {}", all.iter().filter(|p| p.kind == want).map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")))
    }

    async fn tool(&self, name: &str, a: &Value) -> Result<Value, String> {
        let int = |k: &str| a[k].as_i64().ok_or_else(|| format!("{k} is required"));
        let confirmed = a["confirm"].as_bool() == Some(true);
        match name {
            "status" => {
                let s = self.get("/api/status").await?;
                let act = self.get("/api/activity").await?;
                let attention = self.get("/api/attention").await?;
                let queue: Vec<Value> = act["items"].as_array().into_iter().flatten().filter(|r| r["job"].is_object() || r["acquisition"]["state"] == "importing").map(|r| acquisition_row(&r["acquisition"], &r["job"], &r["title"])).collect();
                Ok(json!({
                    "paused": s["paused"], "version": s["version"], "movies": s["movies"], "series": s["series"], "library_gb": gb(&s["library_bytes"]), "free_gb": gb(&s["free_bytes"]), "free_on": s["free_on"],
                    "media_volume_ok": s["volume_ok"], "queue_paused": s["queue_paused"], "warnings": s["warnings"], "downloading": queue,
                    "indexers": self.get("/api/indexers").await?.as_array().into_iter().flatten().map(|i| json!({"name": i["name"], "requests_today": i["usage"]["requests"], "request_limit": i["usage"]["request_limit"], "downloads_today": i["usage"]["grabs"], "download_limit": i["usage"]["grab_limit"], "limits_from": i["usage"]["source"], "failing": i["failing"]})).collect::<Vec<_>>(),
                    "attention": attention.as_array().into_iter().flatten().map(|x| json!({"attention_id": x["item"]["id"], "title": x["title"], "title_id": x["item"]["title_id"], "message": x["item"]["message"], "release": x["item"]["data"]["release"], "reason": x["item"]["data"]["reason"], "since": when(&x["item"]["ts"])})).collect::<Vec<_>>(),
                }))
            }
            "find_title" => {
                let q = a["query"].as_str().unwrap_or("").trim().to_lowercase();
                if q.is_empty() {
                    return Err("query is required".into());
                }
                let kind = a["kind"].as_str();
                let all = self.get("/api/titles").await?;
                let words: Vec<&str> = q.split_whitespace().collect();
                let library: Vec<Value> = all
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|t| kind.is_none_or(|k| t["kind"] == k))
                    .filter(|t| {
                        let hay = format!("{} {}", t["title"].as_str().unwrap_or("").to_lowercase(), t["year"]);
                        words.iter().all(|w| hay.contains(w))
                    })
                    .take(25)
                    .map(|t| json!({"title_id": t["id"], "title": t["title"], "year": t["year"], "kind": t["kind"], "monitored": t["monitored"], "profile": t["profile"], "files": t["file_count"], "size_gb": gb(&t["size"]), "episodes": if t["kind"] == "series" { json!(format!("{} of {} aired", t["episodes_have"], t["episodes_aired"])) } else { Value::Null }, "downloading": t["active"]}))
                    .collect();
                let mut out = json!({"in_library": library});
                if a["lookup"].as_bool() == Some(true) {
                    let k = kind.unwrap_or("movie");
                    let found = self.get(&format!("/api/lookup?kind={k}&q={}", urlencoding::encode(a["query"].as_str().unwrap_or("")))).await?;
                    out["can_be_added"] = json!(found.as_array().into_iter().flatten().take(10).map(|t| json!({"title": t["title"], "year": t["year"], "kind": k, "tmdb_id": t["tmdb_id"], "tvmaze_id": t["tvmaze_id"], "already_in_library_as": t["library_id"], "overview": t["overview"].as_str().map(|o| o.chars().take(160).collect::<String>())})).collect::<Vec<_>>());
                }
                Ok(out)
            }
            "title_detail" => {
                let t = self.get(&format!("/api/titles/{}", int("title_id")?)).await?;
                let rejected_limit = a["rejected_limit"].as_u64().unwrap_or(15) as usize;
                let decisions: Vec<&Value> = t["decisions"].as_array().into_iter().flatten().collect();
                let mut seasons: std::collections::BTreeMap<i64, (u32, u32, Vec<String>)> = Default::default();
                let today = chrono::Local::now().format("%Y-%m-%d").to_string();
                for e in t["episodes"].as_array().into_iter().flatten() {
                    let s = seasons.entry(e["season"].as_i64().unwrap_or(0)).or_default();
                    let aired = e["air_date"].as_str().is_some_and(|d| d <= today.as_str());
                    if aired {
                        s.0 += 1;
                    }
                    if !e["file_id"].is_null() {
                        s.1 += 1;
                    } else if aired && e["monitored"] == true {
                        s.2.push(format!("E{:02}", e["episode"].as_i64().unwrap_or(0)));
                    }
                }
                Ok(json!({
                    "title_id": t["id"], "title": t["title"], "year": t["year"], "kind": t["kind"], "monitored": t["monitored"], "profile": t["profile"], "path": t["path"],
                    "tmdb_id": t["tmdb_id"], "tvdb_id": t["tvdb_id"], "imdb_id": t["imdb_id"], "status": t["status"], "released": t["available"], "last_searched": when(&t["last_search_at"]),
                    "plex": t["plex"]["url"],
                    "files": t["files"].as_array().into_iter().flatten().map(|f| json!({"file_id": f["id"], "path": f["rel_path"], "quality": quality(&f["quality"]), "size_gb": gb(&f["size"]), "video": f["media_info"]["video_codec"], "audio": f["media_info"]["audio_codec"], "audio_languages": f["media_info"]["audio_languages"], "height": f["media_info"]["height"]})).collect::<Vec<_>>(),
                    "seasons": seasons.iter().map(|(n, (aired, have, missing))| json!({"season": n, "aired": aired, "have": have, "missing_monitored": missing})).collect::<Vec<_>>(),
                    "downloads": t["acquisitions"].as_array().into_iter().flatten().take(12).map(|x| acquisition_row(x, &Value::Null, &Value::Null)).collect::<Vec<_>>(),
                    "releases_accepted": decisions.iter().filter(|d| d["accepted"] == true).take(20).map(|d| release_row(d)).collect::<Vec<_>>(),
                    "releases_rejected": decisions.iter().filter(|d| d["accepted"] != true).take(rejected_limit).map(|d| release_row(d)).collect::<Vec<_>>(),
                    "releases_rejected_total": decisions.iter().filter(|d| d["accepted"] != true).count(),
                    "saved_releases": t["saved"].as_array().into_iter().flatten().map(saved_row).collect::<Vec<_>>(),
                }))
            }
            "diagnose" => {
                let id = int("title_id")?;
                let t = self.get(&format!("/api/titles/{id}")).await?;
                let decisions: Vec<&Value> = t["decisions"].as_array().into_iter().flatten().collect();
                let mut reasons: std::collections::BTreeMap<String, (usize, String, String)> = Default::default();
                for d in decisions.iter().filter(|d| d["accepted"] != true) {
                    for r in d["rejections"].as_array().into_iter().flatten() {
                        let e = reasons.entry(r["code"].as_str().unwrap_or("other").to_string()).or_insert((0, r["message"].as_str().unwrap_or("").to_string(), d["release"]["title"].as_str().unwrap_or("").to_string()));
                        e.0 += 1;
                    }
                }
                let mut reasons: Vec<Value> = reasons.into_iter().map(|(code, (n, message, example))| json!({"reason": code, "releases": n, "example_message": message, "example_release": example})).collect();
                reasons.sort_by_key(|r| std::cmp::Reverse(r["releases"].as_u64().unwrap_or(0)));
                let blocklist = self.get("/api/blocklist").await?;
                let attention = self.get("/api/attention").await?;
                let name = t["title"].as_str().unwrap_or("").to_string();
                // Release names use dots where titles use spaces.
                let needle = name.split_whitespace().next().unwrap_or("").to_string();
                let logs = if needle.len() >= 4 { log_lines(&crate::app::log_path(&self.app.data_dir), Some(&needle), Some("warn"), 15).unwrap_or_default() } else { vec![] };
                let has_file = t["file_count"].as_u64().unwrap_or(0) > 0;
                let accepted = decisions.iter().filter(|d| d["accepted"] == true).count();
                let mut findings: Vec<String> = vec![];
                if t["monitored"] != true {
                    findings.push("The title is not monitored, so Spool never searches for it on its own.".into());
                }
                if t["kind"] == "movie" && t["available"] != true {
                    findings.push("The movie has not reached its release date for downloading yet.".into());
                }
                if t["last_search_at"].as_i64().unwrap_or(0) == 0 {
                    findings.push("It has never been searched; run search_releases.".into());
                }
                if decisions.is_empty() {
                    findings.push("No release has been seen for it. The indexers may have nothing, or may be failing; see warnings in the log lines.".into());
                } else if accepted == 0 {
                    findings.push(format!("{} releases were seen and all were rejected; see rejections.", decisions.len()));
                } else if !has_file && t["active"].is_null() {
                    findings.push(format!("{accepted} acceptable releases exist but none is downloading; earlier attempts may have failed or been refused for disk space."));
                }
                Ok(json!({
                    "title": name, "kind": t["kind"], "monitored": t["monitored"], "released": t["available"], "profile": t["profile"], "has_file": has_file, "episodes": if t["kind"] == "series" { json!(format!("{} of {} aired", t["episodes_have"], t["episodes_aired"])) } else { Value::Null },
                    "last_searched": when(&t["last_search_at"]), "downloading_now": t["active"], "findings": findings,
                    "releases_seen": decisions.len(), "releases_acceptable": accepted, "best_acceptable": decisions.iter().filter(|d| d["accepted"] == true).take(3).map(|d| release_row(d)).collect::<Vec<_>>(),
                    "rejections": reasons,
                    "failed_downloads": t["acquisitions"].as_array().into_iter().flatten().filter(|x| x["state"] == "failed" || x["state"] == "import_blocked").take(10).map(|x| json!({"acquisition_id": x["id"], "release": x["release"]["title"], "state": x["state"], "error": x["error"], "at": when(&x["updated_at"])})).collect::<Vec<_>>(),
                    "blocklisted": blocklist.as_array().into_iter().flatten().filter(|b| b["title_id"] == id).map(|b| json!({"blocklist_id": b["id"], "release": b["release_title"], "reason": b["reason"]})).collect::<Vec<_>>(),
                    "attention": attention.as_array().into_iter().flatten().filter(|x| x["item"]["title_id"] == id).map(|x| json!({"attention_id": x["item"]["id"], "message": x["item"]["message"]})).collect::<Vec<_>>(),
                    "saved_releases": t["saved"].as_array().into_iter().flatten().map(saved_row).collect::<Vec<_>>(),
                    "recent_warnings_in_log": logs,
                }))
            }
            "activity" => {
                let act = self.get("/api/activity").await?;
                let limit = a["limit"].as_u64().unwrap_or(20) as usize;
                let rows: Vec<&Value> = act["items"].as_array().into_iter().flatten().collect();
                let live = |r: &&&Value| r["job"].is_object() || ["downloading", "importing", "import_blocked"].contains(&r["acquisition"]["state"].as_str().unwrap_or(""));
                Ok(json!({
                    "queue_paused": act["paused"],
                    "queue": rows.iter().filter(live).map(|r| acquisition_row(&r["acquisition"], &r["job"], &r["title"])).collect::<Vec<_>>(),
                    "finished": rows.iter().filter(|r| !live(r)).take(limit).map(|r| acquisition_row(&r["acquisition"], &Value::Null, &r["title"])).collect::<Vec<_>>(),
                }))
            }
            "logs" => {
                let limit = (a["lines"].as_u64().unwrap_or(60) as usize).clamp(1, 300);
                let (contains, level) = (a["contains"].as_str().map(str::to_string), a["level"].as_str().map(str::to_string));
                let path = crate::app::log_path(&self.app.data_dir);
                let lines = tokio::task::spawn_blocking(move || log_lines(&path, contains.as_deref(), level.as_deref(), limit)).await.map_err(|e| e.to_string())??;
                Ok(json!({"times_are": "UTC", "lines": lines}))
            }
            "archive" => {
                let r = self.get("/api/archive").await?;
                let q = a["query"].as_str().unwrap_or("").to_lowercase();
                let groups: Vec<Value> = r["groups"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|g| q.is_empty() || g["name"].as_str().unwrap_or("").to_lowercase().contains(&q) || g["releases"].as_array().into_iter().flatten().any(|x| x["release"]["title"].as_str().unwrap_or("").to_lowercase().contains(&q)))
                    .take(60)
                    .map(|g| json!({"title": g["name"], "year": g["year"], "kind": g["kind"], "title_id": g["title_id"], "in_library": !g["title_id"].is_null(), "releases": g["releases"].as_array().into_iter().flatten().map(saved_row).collect::<Vec<_>>()}))
                    .collect();
                Ok(json!({"saved_releases": r["count"], "titles": r["groups"].as_array().map(|g| g.len()), "shown": groups}))
            }
            "check_availability" => {
                let r = self.post(&format!("/api/archive/{}/check", int("saved_id")?), json!({})).await?;
                Ok(json!({"still_on_usenet": r["usable"], "articles_found": r["available"][0], "articles_sampled": r["available"][1]}))
            }
            "disk_space" => {
                let r = self.get("/api/space").await?;
                let limit = a["limit"].as_u64().unwrap_or(30) as usize;
                Ok(json!({
                    "free_for_downloading_gb": gb(&r["free"]), "kept_free_gb": gb(&r["kept_free"]), "library_gb": gb(&r["library"]),
                    "locations": r["locations"].as_array().into_iter().flatten().map(|l| json!({"name": l["name"], "free_gb": gb(&l["free"]), "new_titles_go_here": l["new_titles"], "reachable": l["online"]})).collect::<Vec<_>>(),
                    "recycle_folder": {"files": r["recycled"]["files"], "gb": gb(&r["recycled"]["bytes"]), "emptied_after_days": r["recycled"]["days"]},
                    "waiting_for_space": {"downloads": r["waiting"]["count"], "gb": gb(&r["waiting"]["bytes"])},
                    "largest_titles": r["titles"].as_array().into_iter().flatten().take(limit).map(|t| json!({
                        "title_id": t["title_id"], "title": t["title"], "year": t["year"], "kind": t["kind"], "size_gb": gb(&t["size"]), "over_size_target_gb": gb(&t["over_target"]), "files": t["files"], "monitored": t["monitored"],
                        "watched_in_plex": t["watched"], "last_watched": when(&t["last_viewed_at"]), "can_download_again": t["can_download_again"],
                    })).collect::<Vec<_>>(),
                }))
            }
            "bulk_titles" => {
                let ids: Vec<i64> = a["title_ids"].as_array().map(|x| x.iter().filter_map(|v| v.as_i64()).collect()).unwrap_or_default();
                if ids.is_empty() {
                    return Err("title_ids is required".into());
                }
                let action = a["action"].as_str().ok_or("action is required")?;
                // Only what is offered: any other word would go on to the app as it is.
                if !["monitor", "unmonitor", "set_profile", "search", "find_smaller", "refresh", "delete_files", "remove"].contains(&action) {
                    return Err(format!("there is no action called {action}"));
                }
                let delete_files = action == "delete_files" || (action == "remove" && a["delete_files"].as_bool() == Some(true));
                if delete_files && !confirmed {
                    let files = self.app.db.file_counts().map_err(|e| e.to_string())?;
                    let (n, bytes) = ids.iter().filter_map(|id| files.get(id)).fold((0u32, 0u64), |t, f| (t.0 + f.0, t.1 + f.1));
                    return Err(format!("this would delete {n} file(s), {:.1} GB, across {} titles. Call again with confirm=true if the person asked for that.", bytes as f64 / (1u64 << 30) as f64, ids.len()));
                }
                if matches!(action, "delete_files" | "remove") {
                    self.may_delete(ids.iter().map(|id| format!("title {id}")).collect())?;
                }
                let mut body = json!({"ids": ids, "action": match action {
                    "set_profile" => "profile",
                    "find_smaller" => "smaller",
                    "delete_files" => "free",
                    other => other,
                }, "delete_files": delete_files});
                if action == "set_profile" {
                    // A name can belong to a film profile and a series profile; each goes to its own kind.
                    let name = a["profile"].as_str().ok_or("profile is required for set_profile")?;
                    let found: Vec<i64> = ["movie", "series"].iter().filter_map(|k| self.profile_id(name, k).ok()).collect();
                    if found.is_empty() {
                        return Err(self.profile_id(name, "movie").unwrap_err());
                    }
                    let mut changed = 0;
                    for id in found {
                        body["profile_id"] = json!(id);
                        changed += self.post("/api/titles/bulk", body.clone()).await?["done"].as_i64().unwrap_or(0);
                    }
                    return Ok(json!({"titles_changed": changed, "asked_for": ids.len(), "note": "a profile applies only to titles of its own kind"}));
                }
                let r = self.post("/api/titles/bulk", body).await?;
                Ok(match r["started"].as_i64() {
                    Some(n) => json!({"started_for_titles": n, "note": "running in the background, one title at a time; status shows downloads as they start"}),
                    None => json!({"titles_changed": r["done"], "gb_deleted": gb(&r["bytes"]), "asked_for": ids.len()}),
                })
            }
            "subtitles" => {
                let t = self.get(&format!("/api/titles/{}", int("title_id")?)).await?;
                let mut files = vec![];
                for f in t["files"].as_array().into_iter().flatten() {
                    let Some(id) = f["id"].as_i64() else { continue };
                    let s = self.get(&format!("/api/files/{id}/subtitles")).await?;
                    let have: Vec<&str> = s["embedded"].as_array().into_iter().flatten().chain(s["beside"].as_array().into_iter().flatten().map(|b| &b["language"])).filter_map(|v| v.as_str()).collect();
                    files.push(json!({
                        "file_id": id, "file": f["rel_path"],
                        "inside_the_video": s["embedded"],
                        "beside_the_video": s["beside"].as_array().into_iter().flatten().map(|b| json!({
                            "path": b["rel_path"], "language": b["language"], "from": b["source"], "made_for_release": b["release"], "hearing_impaired": b["hearing_impaired"],
                            "timing": match b["sync"]["verdict"].as_str() {
                                None => "not checked",
                                Some(_) if b["sync"]["corrected"] == true => "was out of time; corrected",
                                Some("in_sync") => "in time",
                                Some("shifted") => "out of time by a known amount; check_subtitles with correct=true fixes it",
                                Some("no_match") => "does not fit this film",
                                Some(_) => "could not tell",
                            },
                            "seconds_to_add": b["sync"]["offset"], "checked_against": b["sync"]["method"], "checked": when(&b["sync"]["checked_at"]),
                        })).collect::<Vec<_>>(),
                        "wanted_but_missing": s["wanted"].as_array().into_iter().flatten().filter(|w| !have.contains(&w.as_str().unwrap_or(""))).collect::<Vec<_>>(),
                    }));
                }
                let g = self.app.settings.general();
                Ok(json!({"title": t["title"], "files": files, "search_available": !g.opensubtitles_api_key.is_empty(), "languages_wanted": crate::subs::wanted_languages(&g.subtitle_languages)}))
            }
            "find_subtitles" => {
                let id = int("file_id")?;
                let language = a["language"].as_str().ok_or("language is required")?;
                let r = self.post(&format!("/api/files/{id}/subtitles/auto"), json!({"language": language})).await?;
                Ok(match r["subtitle"].as_object() {
                    Some(s) => json!({"added": s["rel_path"], "language": s["language"], "made_for_release": s["release"], "timing": if s["sync"]["corrected"] == true { "was out of time; corrected" } else if s["sync"]["verdict"] == "in_sync" { "in time" } else { "timed for this exact file; could not be checked further" }, "checked_against": s["sync"]["method"]}),
                    None => json!({"added": null, "note": "nothing was found that is in time with this film"}),
                })
            }
            "check_subtitles" => {
                let id = int("file_id")?;
                let path = a["path"].as_str().ok_or("path is required")?;
                let r = self.post(&format!("/api/files/{id}/subtitles/check"), json!({"rel_path": path, "correct": a["correct"].as_bool() == Some(true)})).await?;
                Ok(json!({"verdict": r["verdict"], "seconds_to_add": r["offset"], "speed_factor": r["rate"], "confidence": r["confidence"], "corrected": r["corrected"], "checked_against": r["method"],
                    "meaning": "confidence of 8 or more means the subtitles belong to this film; under 5 means they do not"}))
            }
            "delete_title_files" => {
                let id = int("title_id")?;
                if !confirmed {
                    let t = self.get(&format!("/api/titles/{id}")).await?;
                    return Err(format!("this would delete {} file(s), {} GB, of {}. Call again with confirm=true if the person asked for that.", t["file_count"], gb(&t["size"]), t["title"]));
                }
                self.may_delete(vec![format!("title {id}")])?;
                let r = self.post(&format!("/api/titles/{id}/free"), json!({})).await?;
                Ok(json!({"title": r["title"], "files_deleted": r["files"], "gb": gb(&r["bytes"]), "note": if r["recycled"] == true { "moved to the recycle folder; it can be put back for a week with restore_deleted, and a person can empty the folder sooner under Activity, Space" } else { "deleted; the space is free now" }}))
            }
            "plex_report" => {
                let r = self.get("/api/plex").await?;
                Ok(json!({"configured": r["configured"], "last_read": when(&r["synced_at"]), "plex_items": r["plex_items"], "matched": r["matched"],
                    "in_plex_not_in_spool": r["plex_only"].as_array().into_iter().flatten().map(|x| json!({"rating_key": x["rating_key"], "title": x["title"], "year": x["year"], "kind": x["kind"], "path": x["path"], "can_track": x["can_track"]})).collect::<Vec<_>>(),
                    "in_spool_with_files_not_in_plex": r["spool_only"]}))
            }
            "get_video" => {
                let body = json!({"url": a["url"], "take": a["take"].as_str().unwrap_or("newest"), "follow": a["follow"].as_bool().unwrap_or(false), "private": a["private"].as_bool().unwrap_or(false)});
                self.post("/api/videos", body).await
            }
            "videos" => {
                let r = self.get("/api/videos").await?;
                Ok(json!({
                    "videos": r["videos"].as_array().into_iter().flatten().take(60).map(|v| json!({
                        "video_id": v["id"], "title": v["title"], "channel": v["channel"], "site": v["site_name"], "state": v["state"], "url": v["url"],
                        "progress": v["progress"], "error": if v["error"].as_str().unwrap_or("").is_empty() { Value::Null } else { v["error"].clone() }, "title_id": v["title_id"],
                    })).collect::<Vec<_>>(),
                    "channels": r["channels"],
                    "ready": r["ready"],
                }))
            }
            "follow_channel" => self.post(&format!("/api/channels/{}/follow", int("title_id")?), json!({"follow": a["follow"].as_bool().ok_or("follow is required")?})).await,
            "lists" => self.get("/api/lists").await,
            "follow_list" => {
                let profile = match a["profile"].as_str() {
                    Some(name) => self.profile_id(name, "movie")?,
                    None => 0,
                };
                self.post("/api/lists", json!({"url": a["url"], "profile_id": profile})).await
            }
            "add_title" => {
                let kind = a["kind"].as_str().ok_or("kind is required")?;
                let g = self.app.settings.general();
                let profile = match a["profile"].as_str() {
                    Some(name) => self.profile_id(name, kind)?,
                    None => {
                        let chosen = if kind == "movie" { g.default_movie_profile } else { g.default_series_profile };
                        let want = if kind == "movie" { "movie" } else { "tv" };
                        if chosen != 0 { chosen } else { self.app.db.profiles().map_err(|e| e.to_string())?.iter().find(|p| p.kind == want).map(|p| p.id).ok_or("no quality profile exists")? }
                    }
                };
                let t = self.post("/api/titles", json!({"kind": kind, "tmdb_id": a["tmdb_id"], "tvmaze_id": a["tvmaze_id"], "profile_id": profile, "monitored": a["monitored"].as_bool().unwrap_or(true), "search": a["search"].as_bool().unwrap_or(true)})).await?;
                Ok(json!({"added": t["title"], "year": t["year"], "title_id": t["id"], "monitored": t["monitored"], "path": t["path"], "searching": a["search"].as_bool().unwrap_or(true)}))
            }
            "make_clip" => {
                let mut body = json!({"title_id": int("title_id")?, "start": a["start"].clone()});
                for k in ["season", "episode", "seconds", "name", "subtitles"] {
                    if !a[k].is_null() {
                        body[k] = a[k].clone();
                    }
                }
                let made = self.post("/api/clips", body).await?;
                let id = made["id"].as_i64().ok_or("the clip was not recorded")?;
                // A clip takes seconds; a long one from a far disk, a minute or two.
                for _ in 0..600 {
                    match self.app.db.clip(id).map_err(|e| e.to_string())? {
                        Some(c) if c.state == "making" => tokio::time::sleep(std::time::Duration::from_millis(500)).await,
                        Some(c) if c.state == "failed" => return Err(format!("the clip could not be made: {}", c.error)),
                        Some(c) => return Ok(self.clip_row(&c)),
                        None => return Err("the clip was removed while it was being made".into()),
                    }
                }
                Ok(json!({"clip_id": id, "state": "making", "note": "still being made; ask clips for it in a while"}))
            }
            "search_dialogue" => {
                let query = a["query"].as_str().ok_or("say what to look for in query")?;
                let found = self.app.search_dialogue(query, a["limit"].as_u64().unwrap_or(30) as usize, a["title_id"].as_i64()).await.map_err(|e| format!("{e:#}"))?;
                let said = |lines: &[crate::dialogue::Line]| lines.iter().map(|l| l.text.replace('\n', " ")).collect::<Vec<_>>().join(" / ");
                let moments: Vec<Value> = found
                    .moments
                    .iter()
                    .enumerate()
                    .map(|(i, m)| {
                        let (start, end) = ((m.start - 2.0).max(0.0), m.end + 1.5);
                        json!({
                            "n": i + 1, "from": m.from, "at": crate::clips::clock(m.start), "said": said(&m.lines), "before": said(&m.before), "after": said(&m.after),
                            "the_words_themselves": m.words, "fit": m.score,
                            "clip": {"title_id": m.title_id, "episode_id": m.episode_id, "start": (start * 10.0).round() / 10.0, "seconds": ((end - start).max(5.0) * 10.0).round() / 10.0},
                        })
                    })
                    .collect();
                let c = &found.coverage;
                Ok(json!({
                    "moments": moments,
                    "by_meaning": found.by_meaning,
                    "searched": format!("{} of {} films and episodes ({} lines)", c.read, c.files, c.lines),
                    "not_yet_searchable": {"without_subtitles_to_read": c.unreadable, "of_which_none_found": c.not_found, "on_locations_away": c.away, "subtitles_can_be_fetched": c.can_fetch, "passages_still_to_place_by_meaning": c.passages - c.placed},
                    "working_on": if c.doing.is_empty() { Value::Null } else { json!(c.doing) },
                    "problems": c.problems,
                }))
            }
            "make_clips" => {
                let list = a["clips"].as_array().ok_or("give clips: a list of title_id, start and seconds")?;
                if list.len() > 100 {
                    return Err("at most 100 clips at once".into());
                }
                let mut out = vec![];
                for c in list {
                    let mut body = json!({"title_id": c["title_id"], "start": c["start"]});
                    for k in ["episode_id", "seconds", "name", "subtitles"] {
                        if !c[k].is_null() {
                            body[k] = c[k].clone();
                        }
                    }
                    out.push(match self.post("/api/clips", body).await {
                        Ok(made) => json!({"clip_id": made["id"], "name": made["name"], "state": made["state"]}),
                        Err(e) => json!({"title_id": c["title_id"], "start": c["start"], "error": e}),
                    });
                }
                Ok(json!({"clips": out, "note": "made one after another in the background; clips says when each is ready"}))
            }
            "clips" => Ok(json!(self.app.db.clips().map_err(|e| e.to_string())?.iter().map(|c| self.clip_row(c)).collect::<Vec<_>>())),
            "delete_clip" => {
                if !confirmed {
                    return Err("removing a clip needs confirm=true".into());
                }
                let id = int("clip_id")?;
                self.api(Method::DELETE, &format!("/api/clips/{id}"), None).await
            }
            "update_title" => {
                let id = int("title_id")?;
                let t = self.get(&format!("/api/titles/{id}")).await?;
                if let (Some(season), Some(m)) = (a["season"].as_i64(), a["monitored"].as_bool()) {
                    self.api(Method::PATCH, &format!("/api/titles/{id}/seasons/{season}"), Some(json!({"monitored": m}))).await?;
                    return Ok(json!({"title": t["title"], "season": season, "monitored": m}));
                }
                let mut body = json!({});
                if let Some(m) = a["monitored"].as_bool() {
                    body["monitored"] = json!(m);
                }
                if let Some(p) = a["profile"].as_str() {
                    body["profile_id"] = json!(self.profile_id(p, t["kind"].as_str().unwrap_or("movie"))?);
                }
                if body.as_object().is_some_and(|o| o.is_empty()) {
                    return Err("nothing to change: give monitored and/or profile".into());
                }
                self.api(Method::PATCH, &format!("/api/titles/{id}"), Some(body.clone())).await?;
                Ok(json!({"title": t["title"], "changed": body}))
            }
            "remove_title" => {
                let id = int("title_id")?;
                let delete_files = a["delete_files"].as_bool() == Some(true);
                if delete_files && !confirmed {
                    let t = self.get(&format!("/api/titles/{id}")).await?;
                    return Err(format!("this would delete {} file(s), {} GB, of {}. Call again with confirm=true if the person asked for that.", t["file_count"], gb(&t["size"]), t["title"]));
                }
                self.may_delete(vec![format!("title {id}")])?;
                let r = self.api(Method::DELETE, &format!("/api/titles/{id}?delete_files={delete_files}"), None).await?;
                Ok(json!({"removed": r["deleted"], "files_deleted": delete_files, "saved_releases": "kept in the archive"}))
            }
            "refresh_title" => {
                let id = int("title_id")?;
                self.post(&format!("/api/titles/{id}/refresh"), json!({})).await?;
                let scan = self.post(&format!("/api/titles/{id}/scan"), json!({})).await?;
                Ok(json!({"refreshed": true, "scan": scan}))
            }
            "search_releases" => {
                let id = int("title_id")?;
                let mut body = json!({"grab": a["grab"].as_bool().unwrap_or(false), "smaller": a["smaller"].as_bool().unwrap_or(false)});
                match (a["season"].as_i64(), a["episode"].as_i64()) {
                    (Some(s), Some(e)) => {
                        let t = self.get(&format!("/api/titles/{id}")).await?;
                        let ep = t["episodes"].as_array().into_iter().flatten().find(|x| x["season"] == s && x["episode"] == e).ok_or_else(|| format!("S{s:02}E{e:02} is not in the episode list"))?;
                        body["episode"] = ep["id"].clone();
                    }
                    (Some(s), None) => body["season"] = json!(s),
                    (None, Some(_)) => return Err("give season along with episode".into()),
                    _ => {}
                }
                // A search that grabs checks each release is still on the servers, which can take
                // minutes. It runs on its own, so a client that stops waiting does not cut it short
                // before it has started anything.
                let grab = body["grab"] == true;
                let (me, path) = (self.clone(), format!("/api/titles/{id}/search"));
                let mut search = tokio::spawn(async move { me.post(&path, body).await });
                let r = match tokio::time::timeout(std::time::Duration::from_secs(if grab { 25 } else { 600 }), &mut search).await {
                    Ok(done) => done.map_err(|e| e.to_string())??,
                    Err(_) => {
                        return Ok(json!({
                            "result": "still searching; it carries on, and what it starts appears in activity",
                            "started": [],
                        }))
                    }
                };
                let limit = a["limit"].as_u64().unwrap_or(15).clamp(1, 100) as usize;
                let contains = a["contains"].as_str().unwrap_or("").to_lowercase();
                let decisions: Vec<&Value> = r["decisions"].as_array().into_iter().flatten().filter(|d| d["release"]["title"].as_str().is_some_and(|n| n.to_lowercase().contains(&contains))).collect();
                let (acceptable, rejected): (Vec<&Value>, Vec<&Value>) = decisions.into_iter().partition(|d| d["accepted"] == true);
                Ok(json!({
                    "result": r["message"], "indexer_errors": r["errors"],
                    "started": r["grabbed"].as_array().into_iter().flatten().map(|x| acquisition_row(x, &Value::Null, &Value::Null)).collect::<Vec<_>>(),
                    "acceptable": acceptable.iter().take(limit).map(|d| release_row(d)).collect::<Vec<_>>(),
                    "acceptable_total": acceptable.len(),
                    "rejected": rejected.iter().take(limit).map(|d| release_row(d)).collect::<Vec<_>>(),
                    "rejected_total": rejected.len(),
                }))
            }
            "download_release" => {
                let body = json!({"another_version": a["keep_both"].as_bool().unwrap_or(false)});
                let r = match (a["release_id"].as_i64(), a["saved_id"].as_i64()) {
                    (Some(id), _) => self.post(&format!("/api/decisions/{id}/grab"), body).await?,
                    (_, Some(id)) => self.post(&format!("/api/archive/{id}/grab"), body).await?,
                    _ => return Err("give release_id or saved_id".into()),
                };
                if r["acquisition"].is_null() {
                    return Ok(json!({"started": false, "note": "that release is already downloading or was just started"}));
                }
                Ok(json!({"started": true, "download": acquisition_row(&r["acquisition"], &Value::Null, &Value::Null)}))
            }
            "manage_download" => {
                let action = a["action"].as_str().ok_or("action is required")?;
                match action {
                    "pause_all" => return self.post("/api/queue/pause", json!({})).await,
                    "resume_all" => return self.post("/api/queue/resume", json!({})).await,
                    _ => {}
                }
                let id = int("acquisition_id")?;
                let api_action = if action == "cancel_and_find_another" { "cancel_blocklist" } else { action };
                self.post(&format!("/api/activity/{id}/{api_action}"), json!({})).await?;
                Ok(json!({"done": action, "acquisition_id": id}))
            }
            "unblock_release" => self.api(Method::DELETE, &format!("/api/blocklist/{}", int("blocklist_id")?), None).await,
            "dismiss_attention" => self.post(&format!("/api/attention/{}/dismiss", int("attention_id")?), json!({})).await,
            "plex_sync" => self.post("/api/plex/sync", json!({})).await,
            "plex_track" => {
                let t = self.post("/api/plex/track", json!({"rating_key": a["rating_key"].as_str().ok_or("rating_key is required")?})).await?;
                Ok(json!({"tracking": t["title"], "title_id": t["id"], "path": t["path"], "monitored": t["monitored"]}))
            }
            "books" => {
                let all = self.get("/api/books").await?;
                let s = &all["status"];
                Ok(json!({
                    "epubs": s["epubs"], "sources": s["sources"], "florilegium": s["florilegium"], "languages": s["languages"], "counts": s["counts"],
                    "books": all["books"].as_array().into_iter().flatten().map(book_row).collect::<Vec<_>>(),
                }))
            }
            "find_book" => {
                let q = a["query"].as_str().unwrap_or("").trim();
                let found = self.get(&format!("/api/books/lookup?q={}", urlencoding::encode(q))).await?;
                Ok(json!(found.as_array().into_iter().flatten().map(|w| json!({"ol_work": w["ol_work"], "title": w["title"], "subtitle": w["subtitle"], "authors": w["authors"], "year": w["year"], "editions": w["editions"], "book_id": w["book_id"]})).collect::<Vec<_>>()))
            }
            "book_detail" => {
                let b = self.get(&format!("/api/books/{}", int("book_id")?)).await?;
                let mut row = book_row(&b);
                for k in ["subtitle", "description", "language", "isbns", "candidates", "chosen", "turned_down", "file", "opened_title", "receipt"] {
                    row[k] = b[k].clone();
                }
                Ok(row)
            }
            "add_book" => {
                let b = match a["md5"].as_str().filter(|m| !m.trim().is_empty()) {
                    Some(md5) => self.post("/api/books", json!({"md5": md5})).await?,
                    None => self.post("/api/books", json!({"ol_work": a["ol_work"].as_str().ok_or("ol_work or md5 is required")?, "language": a["language"], "formats": a["formats"].as_array().cloned().unwrap_or_default()})).await?,
                };
                Ok(book_row(&b))
            }
            "manage_book" => {
                let id = int("book_id")?;
                let b = match a["action"].as_str().unwrap_or("") {
                    "choose" => self.post(&format!("/api/books/{id}/choose"), json!({"md5": a["md5"].as_str().ok_or("md5 is required to choose")?})).await?,
                    "retry" => self.post(&format!("/api/books/{id}/retry"), json!({})).await?,
                    "send" => self.post(&format!("/api/books/{id}/send"), json!({})).await?,
                    "want_audiobook" => self.post(&format!("/api/books/{id}/audio"), json!({})).await?,
                    "search_audiobook" => self.post(&format!("/api/books/{id}/audio/search"), json!({})).await?,
                    "drop_audiobook" => self.api(Method::DELETE, &format!("/api/books/{id}/audio"), None).await?,
                    other => return Err(format!("unknown action {other:?}")),
                };
                Ok(book_row(&b))
            }
            "remove_book" => {
                let id = int("book_id")?;
                let delete_file = a["delete_file"].as_bool() == Some(true);
                if delete_file && !confirmed {
                    return Err("deleting the EPUB needs confirm=true, and only when the person asked for it".into());
                }
                self.may_delete(vec![format!("book {id}")])?;
                self.api(Method::DELETE, &format!("/api/books/{id}?delete_file={delete_file}"), None).await
            }
            "music" => {
                let lib = self.get("/api/music").await?;
                let w = self.get("/api/music/wants").await?;
                Ok(json!({"library": lib["status"], "wanted": w["wants"].as_array().into_iter().flatten().map(|x| album_row(&x["want"])).collect::<Vec<_>>()}))
            }
            "find_album" => {
                let q = a["query"].as_str().unwrap_or("").trim();
                let q = urlencoding::encode(q);
                let artist = self.get(&format!("/api/music/find/artist?q={q}")).await?;
                let found = self.get(&format!("/api/music/find?q={q}")).await?;
                let row = |r: &Value| json!({"mbid": r["group"]["mbid"], "title": r["group"]["title"], "artist": r["group"]["artist"], "year": r["group"]["year"], "kind": r["group"]["kind"], "in_library": r["have"], "want_id": r["want_id"]});
                let own: Vec<Value> = artist["albums"].as_array().into_iter().flatten().map(row).collect();
                let others: Vec<Value> = found.as_array().into_iter().flatten().filter(|r| !own.iter().any(|o| o["mbid"] == r["group"]["mbid"])).map(row).collect();
                Ok(json!({"artist": artist["artist"], "artist_albums": own, "other_matches": others}))
            }
            "want_album" => {
                let w = self.post("/api/music/wants", json!({"mbid": a["mbid"].as_str().ok_or("mbid is required")?})).await?;
                Ok(album_row(&w["want"]))
            }
            "manage_album" => {
                let id = int("want_id")?;
                match a["action"].as_str().unwrap_or("") {
                    "search" => Ok(album_row(&self.post(&format!("/api/music/wants/{id}/search"), json!({})).await?["want"])),
                    "remove" => self.api(Method::DELETE, &format!("/api/music/wants/{id}"), None).await,
                    other => Err(format!("unknown action {other:?}")),
                }
            }
            "run_task" => {
                let name = a["name"].as_str().ok_or("name is required")?;
                self.post(&format!("/api/tasks/{name}"), json!({})).await?;
                Ok(json!({"started": name, "note": "runs in the background; its result appears in status warnings or logs"}))
            }
            "delete_file" => {
                let id = int("file_id")?;
                if !confirmed {
                    return Err("deleting a media file needs confirm=true, and only when the person asked for it".into());
                }
                let title = self.app.db.file(id).ok().flatten().ok_or("no such file")?.title_id;
                self.may_delete(vec![format!("title {title}")])?;
                self.api(Method::DELETE, &format!("/api/files/{id}"), None).await
            }
            "library" => {
                let mut query = vec![];
                for (from, to) in [("kind", "kind"), ("genre", "genre"), ("query", "q"), ("added_within_days", "days"), ("watched", "watched"), ("sort", "sort"), ("limit", "limit")] {
                    let v = match &a[from] {
                        Value::String(s) => s.clone(),
                        Value::Number(n) => n.to_string(),
                        Value::Bool(b) => b.to_string(),
                        _ => continue,
                    };
                    query.push(format!("{to}={}", urlencoding::encode(&v)));
                }
                let r = self.get(&format!("/api/titles/brief?{}", query.join("&"))).await?;
                Ok(json!({
                    "total": r["total"],
                    "titles": r["titles"].as_array().into_iter().flatten().map(|t| {
                        let mut v = json!({"title_id": t["id"], "title": t["title"], "year": t["year"], "kind": t["kind"], "genres": t["genres"], "added": when(&t["added_at"]), "monitored": t["monitored"], "files": t["files"]});
                        if t["kind"] == "series" {
                            v["episodes"] = json!(format!("{} of {}", t["episodes_have"], t["episodes_aired"]));
                        }
                        if t.get("watched").is_some() {
                            v["watched_in_plex"] = t["watched"].clone();
                        }
                        v
                    }).collect::<Vec<_>>(),
                }))
            }
            "set_file_quality" => {
                let id = int("file_id")?;
                let quality = a["quality"].as_str().ok_or("which quality?")?;
                let r = self.api(Method::PATCH, &format!("/api/files/{id}"), Some(json!({"quality": quality}))).await?;
                Ok(json!({"path": r["file"]["rel_path"], "quality": r["file"]["quality"]["quality"]}))
            }
            "recently_deleted" => {
                let r = self.get("/api/recycled").await?;
                Ok(json!(r.as_array().into_iter().flatten().take(100).map(|g| json!({"restore_id": g["batch"], "names": g["names"], "and_more": g["more"], "what_happened": g["why"], "when": when(&g["at"]), "files": g["files"], "gb": gb(&g["bytes"]), "gone_for_good": when(&g["until"])})).collect::<Vec<_>>()))
            }
            "restore_deleted" => self.post(&format!("/api/recycled/{}/restore", int("restore_id")?), json!({})).await,
            "health" => self.get("/api/health").await,
            "restart_check" => self.get("/api/busy").await,
            "locations" => {
                let r = self.get("/api/locations").await?;
                Ok(json!(r.as_array().into_iter().flatten().map(|l| json!({"location_id": l["id"], "name": l["name"], "reachable": l["online"], "spool_manages_it": l["manage"], "new_titles_go_here": l["new_titles"], "titles": l["titles"], "used_gb": gb(&l["bytes"]), "free_gb": gb(&l["free"]), "movies_folder": l["movie_root"], "series_folder": l["series_root"]})).collect::<Vec<_>>()))
            }
            "check_location" => self.post(&format!("/api/locations/{}/check", int("location_id")?), json!({})).await,
            "look_through_location" | "add_from_location" => {
                let id = int("location_id")?;
                let started = if name == "look_through_location" {
                    self.post(&format!("/api/locations/{id}/look"), json!({})).await
                } else {
                    self.post(&format!("/api/locations/{id}/add"), json!({"picks": a.get("picks").cloned().unwrap_or(json!([])), "monitor": a["monitor"].as_bool().unwrap_or(false)})).await
                };
                // Already under way is not a failure: the result is waited for all the same.
                if let Err(e) = started {
                    if !e.contains("already") {
                        return Err(e);
                    }
                }
                let mut found = Value::Null;
                for _ in 0..80 {
                    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
                    found = self.get(&format!("/api/locations/{id}/found")).await?;
                    if found["running"] != true {
                        break;
                    }
                }
                if found["running"] == true {
                    return Ok(json!({"still_running": true, "done": found["done"], "of": found["total"], "note": "ask again in a minute for the result"}));
                }
                let folders = |state: &str| found["found"].as_array().into_iter().flatten().filter(|f| f["state"] == state).map(|f| json!({"folder": f["folder"], "note": f["note"], "could_be": f["matches"].as_array().into_iter().flatten().take(4).map(|m| json!({"title": m["title"], "year": m["year"], "tmdb_id": m["tmdb_id"], "tvdb_id": m["tvdb_id"]})).collect::<Vec<_>>()})).collect::<Vec<_>>();
                let count = |state: &str| found["found"].as_array().into_iter().flatten().filter(|f| f["state"] == state).count();
                Ok(json!({"result": found["message"], "to_add": count("new"), "added": count("added"), "already_in_library": count("have"), "unclear": folders("unclear"), "not_recognised": folders("unknown"), "failed": folders("failed")}))
            }
            "move_titles" => self.post("/api/titles/move", json!({"ids": a["title_ids"], "location": int("location_id")?})).await,
            "compact_versions" => {
                let r = self.get("/api/compact").await?;
                Ok(json!({
                    "made_with": r["means_say"],
                    "made": {"files": r["made"]["files"], "gb": gb(&r["made"]["bytes"]), "originals_gb": gb(&r["made"]["original_bytes"])},
                    "would_gain": {"files": r["would"]["files"], "gb": gb(&r["would"]["bytes"]), "originals_gb": gb(&r["would"]["original_bytes"]), "hours_of_film": (r["would"]["running_secs"].as_f64().unwrap_or(0.0) / 360.0).round() / 10.0},
                    "get_none_because": r["why_not"],
                    "being_made": r["making"]["now"],
                    "waiting": r["making"]["waiting_count"],
                }))
            }
            "make_compact_versions" => {
                if a["everything"].as_bool() == Some(true) {
                    self.post("/api/compact/everything", json!({"count": a["count"]})).await
                } else {
                    self.post("/api/compact", json!({"title_ids": a["title_ids"]})).await
                }
            }
            "cancel_compact_versions" => self.post("/api/compact/cancel", json!({})).await,
            "links" => self.get("/api/links").await,
            "cancel_moves" => self.post("/api/titles/move/cancel", if a["title_ids"].is_array() { json!({"ids": a["title_ids"]}) } else { json!({}) }).await,
            "collections" => {
                let (groups, titles) = (self.get("/api/collections").await?, self.get("/api/titles").await?);
                let titles = titles.get("titles").cloned().unwrap_or(titles);
                let named = |id: &Value| titles.as_array().into_iter().flatten().find(|t| t["id"] == *id).map(|t| t["title"].clone()).unwrap_or(Value::Null);
                Ok(json!(groups.as_array().into_iter().flatten().map(|g| json!({
                    "name": g["name"], "kind": g["kind"], "in_your_own_order": g["ordered"], "watch_next": if g["next"].is_null() { Value::Null } else { named(&g["next"]) },
                    "members": g["members"].as_array().into_iter().flatten().map(|m| json!({"title_id": m["title_id"], "title": named(&m["title_id"]), "year": m["year"], "role": m["role"], "place_in_story": m["story"], "watched": m["watched"]})).collect::<Vec<_>>(),
                    "not_in_library": g["missing"].as_array().into_iter().flatten().map(|m| json!({"title": m["title"], "year": m["year"], "format": m["format"], "episodes": m["episodes"], "role": m["role"], "anilist_id": if m["anilist_id"] == 0 { Value::Null } else { m["anilist_id"].clone() }, "tmdb_id": m["tmdb_id"], "can_add": m["can_add"]})).collect::<Vec<_>>(),
                })).collect::<Vec<_>>()))
            }
            "add_missing_work" => {
                let body = match (a["tmdb_id"].as_u64(), a["anilist_id"].as_u64()) {
                    (Some(t), _) => json!({"tmdb_id": t}),
                    (_, Some(n)) => json!({"anilist_id": n}),
                    _ => return Err("give anilist_id or tmdb_id".into()),
                };
                let t = self.post("/api/collections/add", body).await?;
                Ok(json!({"added": t["title"], "title_id": t["id"], "kind": t["kind"]}))
            }
            "film_to_series" => {
                let t = self.post(&format!("/api/titles/{}/to-series", int("title_id")?), json!({})).await?;
                Ok(json!({"now_a_series": t["title"], "title_id": t["id"], "monitored": t["monitored"]}))
            }
            "discover" => {
                let q = a["query"].as_str().ok_or("query is required")?;
                let r = self.get(&format!("/api/lookup/all?q={}", urlencoding::encode(q))).await?;
                let brief = |list: &Value| list.as_array().into_iter().flatten().take(8).map(|t| json!({"title": t["title"], "year": t["year"], "tmdb_id": t["tmdb_id"], "tvmaze_id": t["tvmaze_id"], "in_library_as_title_id": t["library_id"], "anime": t["anime"], "overview": t["overview"].as_str().map(|o| o.chars().take(160).collect::<String>())})).collect::<Vec<_>>();
                Ok(json!({"films": brief(&r["movies"]), "series": brief(&r["series"]), "films_could_not_be_searched": r["movies_error"]}))
            }
            "profile_fit" => {
                let r = self.get("/api/profiles/fit").await?;
                Ok(json!(r.as_array().into_iter().flatten().map(|f| json!({"location": f["location"], "profile": f["profile"], "kind": f["kind"], "titles": f["titles"], "monitored": f["monitored"], "files": f["files"], "files_in_a_quality_not_allowed": f["not_allowed"], "files_over_size_target": f["over_target"], "over_target_gb": gb(&f["over_bytes"]), "files_it_would_upgrade": f["below_cutoff"], "note": f["note"]})).collect::<Vec<_>>()))
            }
            other => Err(format!("unknown tool: {other}")),
        }
    }
}

fn saved_row(n: &Value) -> Value {
    json!({"saved_id": n["id"], "name": n["release"]["title"], "quality": quality(&n["quality"]), "size_gb": gb(&n["release"]["size"]), "covers": n["covers"], "kept_as": n["source"], "saved": when(&n["fetched_at"]),
        "on_usenet": match n["available"].as_array() { Some(a) => json!(format!("{} of {} sampled articles found", a[0], a[1])), None => json!("not checked") }})
}

fn tool_text(v: &Value, is_error: bool) -> Value {
    let text = match v {
        Value::String(s) => s.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    };
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}
