//! SQLite storage. Rows keep the columns queries filter on, plus a JSON document with the rest,
//! so the schema stays small while the models grow.

use anyhow::{Context, Result};
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};
use std::path::Path;
use std::sync::Arc;

#[derive(Clone)]
pub struct Db(Arc<Mutex<Connection>>);

/// The database, as a list of steps. A new database takes them all in order; one that has
/// taken some takes the rest. A step is never changed once a database has taken it: what
/// comes next is a new step at the end.
const MIGRATIONS: &[&str] = &[
    r#"
    -- The tables.

    CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);

    CREATE TABLE profiles (id INTEGER PRIMARY KEY, kind TEXT NOT NULL, name TEXT NOT NULL, data TEXT NOT NULL);

    CREATE TABLE indexers (id INTEGER PRIMARY KEY, name TEXT NOT NULL, data TEXT NOT NULL);

    CREATE TABLE titles (
        id INTEGER PRIMARY KEY,
        kind TEXT NOT NULL,
        title TEXT NOT NULL,
        year INTEGER NOT NULL DEFAULT 0,
        monitored INTEGER NOT NULL DEFAULT 1,
        profile_id INTEGER NOT NULL DEFAULT 0,
        path TEXT NOT NULL DEFAULT '',
        tmdb_id INTEGER, tvdb_id INTEGER, tvmaze_id INTEGER, imdb_id TEXT,
        data TEXT NOT NULL
    );

    CREATE TABLE files (
        id INTEGER PRIMARY KEY,
        title_id INTEGER NOT NULL REFERENCES titles(id) ON DELETE CASCADE,
        rel_path TEXT NOT NULL,
        size INTEGER NOT NULL DEFAULT 0,
        data TEXT NOT NULL
    );

    CREATE TABLE episodes (
        id INTEGER PRIMARY KEY,
        title_id INTEGER NOT NULL REFERENCES titles(id) ON DELETE CASCADE,
        season INTEGER NOT NULL,
        episode INTEGER NOT NULL,
        air_date TEXT,
        monitored INTEGER NOT NULL DEFAULT 1,
        file_id INTEGER REFERENCES files(id) ON DELETE SET NULL,
        data TEXT NOT NULL,
        UNIQUE(title_id, season, episode)
    );

    CREATE TABLE acquisitions (
        id INTEGER PRIMARY KEY,
        title_id INTEGER NOT NULL REFERENCES titles(id) ON DELETE CASCADE,
        state TEXT NOT NULL,
        job_id TEXT,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        data TEXT NOT NULL
    );

    CREATE TABLE history (
        id INTEGER PRIMARY KEY,
        ts INTEGER NOT NULL,
        title_id INTEGER,
        kind TEXT NOT NULL,
        data TEXT NOT NULL
    );

    CREATE TABLE decisions (
        id INTEGER PRIMARY KEY,
        ts INTEGER NOT NULL,
        title_id INTEGER NOT NULL,
        release_title TEXT NOT NULL,
        accepted INTEGER NOT NULL,
        data TEXT NOT NULL
    );

    CREATE TABLE blocklist (
        id INTEGER PRIMARY KEY,
        ts INTEGER NOT NULL,
        title_id INTEGER NOT NULL,
        guid TEXT NOT NULL,
        release_title TEXT NOT NULL,
        reason TEXT NOT NULL
    );

    CREATE TABLE attention (
        id INTEGER PRIMARY KEY,
        ts INTEGER NOT NULL,
        kind TEXT NOT NULL,
        title_id INTEGER,
        acquisition_id INTEGER,
        message TEXT NOT NULL,
        data TEXT NOT NULL,
        resolved_at INTEGER
    );

    CREATE TABLE journal (
        id INTEGER PRIMARY KEY,
        ts INTEGER NOT NULL,
        acquisition_id INTEGER,
        state TEXT NOT NULL,
        data TEXT NOT NULL
    );

    CREATE TABLE nzbs (
        id INTEGER PRIMARY KEY,
        kind TEXT NOT NULL,
        tmdb_id INTEGER, tvdb_id INTEGER, imdb_id TEXT,
        name TEXT NOT NULL,
        year INTEGER NOT NULL DEFAULT 0,
        release_title TEXT NOT NULL,
        size INTEGER NOT NULL DEFAULT 0,
        fetched_at INTEGER NOT NULL,
        data TEXT NOT NULL
    );

    CREATE TABLE plex_items (
        rating_key TEXT PRIMARY KEY,
        kind TEXT NOT NULL,
        title TEXT NOT NULL,
        year INTEGER NOT NULL DEFAULT 0,
        tmdb_id INTEGER, tvdb_id INTEGER, imdb_id TEXT,
        data TEXT NOT NULL
    );

    CREATE TABLE indexer_usage (
        day TEXT NOT NULL,
        indexer_id INTEGER NOT NULL,
        requests INTEGER NOT NULL DEFAULT 0,
        grabs INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (day, indexer_id)
    );

    CREATE TABLE watched (
        kind TEXT NOT NULL,
        ref_id INTEGER NOT NULL,
        position REAL NOT NULL DEFAULT 0,
        played INTEGER NOT NULL DEFAULT 0,
        play_count INTEGER NOT NULL DEFAULT 0,
        favorite INTEGER NOT NULL DEFAULT 0,
        last_played_at INTEGER NOT NULL DEFAULT 0,
        updated_at INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (kind, ref_id)
    );

    CREATE TABLE revision (id INTEGER PRIMARY KEY CHECK (id = 1), n INTEGER NOT NULL);

    CREATE TABLE changes (
        kind TEXT NOT NULL,
        ref_id INTEGER NOT NULL,
        title_id INTEGER NOT NULL,
        rev INTEGER NOT NULL,
        removed INTEGER NOT NULL DEFAULT 0,
        at INTEGER NOT NULL,
        PRIMARY KEY (kind, ref_id)
    );

    CREATE TABLE anime (
        id INTEGER PRIMARY KEY,
        depth INTEGER NOT NULL,
        fetched_at INTEGER NOT NULL,
        data TEXT NOT NULL
    );

    CREATE TABLE film_sets (
        id INTEGER PRIMARY KEY,
        fetched_at INTEGER NOT NULL,
        data TEXT NOT NULL
    );

    INSERT INTO revision VALUES (1, 0);

    -- What they are looked up by.

    CREATE UNIQUE INDEX titles_tmdb ON titles(kind, tmdb_id) WHERE tmdb_id IS NOT NULL;

    CREATE UNIQUE INDEX titles_tvdb ON titles(kind, tvdb_id) WHERE tvdb_id IS NOT NULL;

    CREATE INDEX files_title ON files(title_id);

    CREATE INDEX acquisitions_state ON acquisitions(state);

    CREATE INDEX acquisitions_job ON acquisitions(job_id);

    CREATE INDEX history_title ON history(title_id, ts);

    CREATE INDEX decisions_title ON decisions(title_id, ts);

    CREATE INDEX blocklist_title ON blocklist(title_id);

    CREATE UNIQUE INDEX nzbs_release ON nzbs(kind, COALESCE(tmdb_id, 0), COALESCE(tvdb_id, 0), release_title);

    CREATE INDEX nzbs_tmdb ON nzbs(tmdb_id);

    CREATE INDEX nzbs_tvdb ON nzbs(tvdb_id);

    CREATE INDEX plex_tmdb ON plex_items(tmdb_id);

    CREATE INDEX plex_tvdb ON plex_items(tvdb_id);

    CREATE INDEX changes_rev ON changes(rev);

    -- Every change to what a player or another Spool would show is counted, so that either can ask what has changed since it last looked.

    CREATE TRIGGER titles_added AFTER INSERT ON titles
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('title', NEW.id, NEW.id, (SELECT n FROM revision), 0, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER titles_removed AFTER DELETE ON titles
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('title', OLD.id, OLD.id, (SELECT n FROM revision), 1, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER files_added AFTER INSERT ON files
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('file', NEW.id, NEW.title_id, (SELECT n FROM revision), 0, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER files_changed AFTER UPDATE ON files
    WHEN OLD.data IS NOT NEW.data OR OLD.rel_path IS NOT NEW.rel_path OR OLD.size IS NOT NEW.size OR OLD.title_id IS NOT NEW.title_id
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('file', NEW.id, NEW.title_id, (SELECT n FROM revision), 0, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER files_removed AFTER DELETE ON files
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('file', OLD.id, OLD.title_id, (SELECT n FROM revision), 1, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER episodes_added AFTER INSERT ON episodes
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('episode', NEW.id, NEW.title_id, (SELECT n FROM revision), 0, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER episodes_changed AFTER UPDATE ON episodes
    WHEN OLD.data IS NOT NEW.data OR OLD.monitored IS NOT NEW.monitored OR OLD.file_id IS NOT NEW.file_id OR OLD.air_date IS NOT NEW.air_date
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('episode', NEW.id, NEW.title_id, (SELECT n FROM revision), 0, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER episodes_removed AFTER DELETE ON episodes
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('episode', OLD.id, OLD.title_id, (SELECT n FROM revision), 1, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER acquisitions_added AFTER INSERT ON acquisitions
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('activity', NEW.title_id, NEW.title_id, (SELECT n FROM revision), 0, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER acquisitions_changed AFTER UPDATE ON acquisitions
    WHEN OLD.state IS NOT NEW.state
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('activity', NEW.title_id, NEW.title_id, (SELECT n FROM revision), 0, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER acquisitions_removed AFTER DELETE ON acquisitions
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('activity', OLD.title_id, OLD.title_id, (SELECT n FROM revision), 0, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER profiles_renamed AFTER UPDATE ON profiles
    WHEN OLD.name IS NOT NEW.name
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at)
            SELECT 'activity', id, id, (SELECT n FROM revision), 0, CAST(strftime('%s','now') AS INTEGER) FROM titles WHERE profile_id = NEW.id
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER profiles_removed AFTER DELETE ON profiles
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at)
            SELECT 'activity', id, id, (SELECT n FROM revision), 0, CAST(strftime('%s','now') AS INTEGER) FROM titles WHERE profile_id = OLD.id
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER watched_added AFTER INSERT ON watched
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('watched_' || NEW.kind, NEW.ref_id, CASE NEW.kind WHEN 'episode' THEN COALESCE((SELECT title_id FROM episodes WHERE id = NEW.ref_id), 0) ELSE NEW.ref_id END, (SELECT n FROM revision), 0, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER watched_changed AFTER UPDATE ON watched
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('watched_' || NEW.kind, NEW.ref_id, CASE NEW.kind WHEN 'episode' THEN COALESCE((SELECT title_id FROM episodes WHERE id = NEW.ref_id), 0) ELSE NEW.ref_id END, (SELECT n FROM revision), 0, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER watched_removed AFTER DELETE ON watched
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('watched_' || OLD.kind, OLD.ref_id, CASE OLD.kind WHEN 'episode' THEN COALESCE((SELECT title_id FROM episodes WHERE id = OLD.ref_id), 0) ELSE OLD.ref_id END, (SELECT n FROM revision), 1, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER titles_changed AFTER UPDATE ON titles
    WHEN json_remove(OLD.data, '$.id', '$.last_search_at', '$.last_refresh_at', '$.details_at', '$.anime_checked_at', '$.series_checked') IS NOT json_remove(NEW.data, '$.id', '$.last_search_at', '$.last_refresh_at', '$.details_at', '$.anime_checked_at', '$.series_checked')
        OR OLD.monitored IS NOT NEW.monitored OR OLD.profile_id IS NOT NEW.profile_id OR OLD.path IS NOT NEW.path
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('title', NEW.id, NEW.id, (SELECT n FROM revision), 0, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;
    "#,
    r#"
    -- The people who play. Each has a name and a password of their own, and what they have
    -- watched is theirs.
    CREATE TABLE accounts (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL UNIQUE COLLATE NOCASE,
        -- Kept as a hash; empty when the account has none.
        password TEXT NOT NULL DEFAULT '',
        enabled INTEGER NOT NULL DEFAULT 1,
        created_at INTEGER NOT NULL DEFAULT 0
    );

    -- A player that is signed in: the token it holds, whose it is, and what it said it was.
    CREATE TABLE devices (
        token TEXT PRIMARY KEY,
        account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
        name TEXT NOT NULL DEFAULT '',
        client TEXT NOT NULL DEFAULT '',
        created_at INTEGER NOT NULL DEFAULT 0,
        seen_at INTEGER NOT NULL DEFAULT 0
    );

    -- Each time something was played: who, what, on what, from which machine and for how long.
    CREATE TABLE plays (
        id INTEGER PRIMARY KEY,
        account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
        kind TEXT NOT NULL,
        ref_id INTEGER NOT NULL,
        title_id INTEGER NOT NULL,
        -- As it was called then, so that the record outlives the title.
        title TEXT NOT NULL,
        device TEXT NOT NULL DEFAULT '',
        -- The linked machine it came from; empty when it came through this Spool.
        source TEXT NOT NULL DEFAULT '',
        started_at INTEGER NOT NULL,
        ended_at INTEGER NOT NULL,
        -- Seconds of it watched in this sitting, and where in it the player had got to.
        seconds REAL NOT NULL DEFAULT 0,
        position REAL NOT NULL DEFAULT 0,
        finished INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX plays_account ON plays(account_id, started_at);

    -- The one sign-in there was becomes the first account, and the players signed in with it
    -- stay signed in. Wherever anything was watched or anyone was signed in there is a first
    -- account to keep it, under the name there was or the one it went by when none was set.
    INSERT INTO accounts(id, name, password, created_at)
        SELECT 1,
            COALESCE(NULLIF((SELECT json_extract(value, '$.players_username') FROM settings WHERE key = 'general'), ''), 'spool'),
            COALESCE((SELECT json_extract(value, '$.players_password') FROM settings WHERE key = 'general'), ''),
            CAST(strftime('%s','now') AS INTEGER)
        WHERE EXISTS (SELECT 1 FROM settings WHERE key = 'general' AND COALESCE(json_extract(value, '$.players_username'), '') <> '')
            OR EXISTS (SELECT 1 FROM watched)
            OR EXISTS (SELECT 1 FROM settings WHERE key = 'player_tokens' AND json_array_length(value) > 0);
    INSERT OR IGNORE INTO devices(token, account_id, created_at)
        SELECT j.value, 1, CAST(strftime('%s','now') AS INTEGER) FROM settings s, json_each(s.value) j
        WHERE s.key = 'player_tokens' AND EXISTS (SELECT 1 FROM accounts WHERE id = 1);
    DELETE FROM settings WHERE key = 'player_tokens';
    UPDATE settings SET value = json_remove(value, '$.players_username', '$.players_password') WHERE key = 'general';

    -- What has been watched is one account's, and what was watched before is the first one's.
    DROP TRIGGER watched_added;
    DROP TRIGGER watched_changed;
    DROP TRIGGER watched_removed;
    ALTER TABLE watched RENAME TO watched_before;
    CREATE TABLE watched (
        account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
        kind TEXT NOT NULL,
        ref_id INTEGER NOT NULL,
        position REAL NOT NULL DEFAULT 0,
        played INTEGER NOT NULL DEFAULT 0,
        play_count INTEGER NOT NULL DEFAULT 0,
        favorite INTEGER NOT NULL DEFAULT 0,
        last_played_at INTEGER NOT NULL DEFAULT 0,
        updated_at INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (account_id, kind, ref_id)
    );
    INSERT INTO watched SELECT 1, kind, ref_id, position, played, play_count, favorite, last_played_at, updated_at FROM watched_before WHERE EXISTS (SELECT 1 FROM accounts WHERE id = 1);
    DROP TABLE watched_before;

    CREATE TRIGGER watched_added AFTER INSERT ON watched
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('watched_' || NEW.kind, NEW.ref_id, CASE NEW.kind WHEN 'episode' THEN COALESCE((SELECT title_id FROM episodes WHERE id = NEW.ref_id), 0) ELSE NEW.ref_id END, (SELECT n FROM revision), 0, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER watched_changed AFTER UPDATE ON watched
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('watched_' || NEW.kind, NEW.ref_id, CASE NEW.kind WHEN 'episode' THEN COALESCE((SELECT title_id FROM episodes WHERE id = NEW.ref_id), 0) ELSE NEW.ref_id END, (SELECT n FROM revision), 0, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;

    CREATE TRIGGER watched_removed AFTER DELETE ON watched
    BEGIN
        UPDATE revision SET n = n + 1;
        INSERT INTO changes(kind, ref_id, title_id, rev, removed, at) VALUES ('watched_' || OLD.kind, OLD.ref_id, CASE OLD.kind WHEN 'episode' THEN COALESCE((SELECT title_id FROM episodes WHERE id = OLD.ref_id), 0) ELSE OLD.ref_id END, (SELECT n FROM revision), 1, CAST(strftime('%s','now') AS INTEGER))
            ON CONFLICT(kind, ref_id) DO UPDATE SET title_id = excluded.title_id, rev = excluded.rev, removed = excluded.removed, at = excluded.at;
    END;
    "#,
    r#"
    -- What someone has asked for: a film or a series that is not in the library, named by the
    -- ids it is looked up by. Once it is added, the title it became.
    CREATE TABLE asks (
        id INTEGER PRIMARY KEY,
        account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
        kind TEXT NOT NULL,
        tmdb_id INTEGER,
        tvmaze_id INTEGER,
        tvdb_id INTEGER,
        title TEXT NOT NULL,
        year INTEGER NOT NULL DEFAULT 0,
        poster TEXT NOT NULL DEFAULT '',
        -- "asked", "added" or "declined".
        state TEXT NOT NULL DEFAULT 'asked',
        title_id INTEGER REFERENCES titles(id) ON DELETE SET NULL,
        asked_at INTEGER NOT NULL,
        answered_at INTEGER NOT NULL DEFAULT 0
    );
    -- One ask of a title to an account, however many times it is sent.
    CREATE UNIQUE INDEX asks_one ON asks(account_id, kind, COALESCE(tmdb_id, 0), COALESCE(tvmaze_id, 0));

    -- Whether what an account asks for is added without waiting for anyone to say so.
    ALTER TABLE accounts ADD COLUMN adds INTEGER NOT NULL DEFAULT 0;
    "#,
    r#"
    -- Whether an account, away from home, is shown only what has a compact version, and
    -- given that version of it.
    ALTER TABLE accounts ADD COLUMN compact_away INTEGER NOT NULL DEFAULT 0;
    "#,
    r#"
    -- A compact version of a wide film was labelled by its height alone, so 1920 by 1038 read
    -- as 480p. Label those by the screen the picture is made for.

    UPDATE files SET data = json_set(data, '$.quality.quality', replace(json_extract(data, '$.quality.quality'), '-480p', '-2160p'))
        WHERE json_extract(data, '$.compact_of') IS NOT NULL AND json_extract(data, '$.quality.quality') LIKE '%-480p'
        AND (json_extract(data, '$.media_info.width') > 1920 OR json_extract(data, '$.media_info.height') > 1080);
    UPDATE files SET data = json_set(data, '$.quality.quality', replace(json_extract(data, '$.quality.quality'), '-480p', '-1080p'))
        WHERE json_extract(data, '$.compact_of') IS NOT NULL AND json_extract(data, '$.quality.quality') LIKE '%-480p'
        AND (json_extract(data, '$.media_info.width') > 1280 OR json_extract(data, '$.media_info.height') > 720);
    UPDATE files SET data = json_set(data, '$.quality.quality', replace(json_extract(data, '$.quality.quality'), '-480p', '-720p'))
        WHERE json_extract(data, '$.compact_of') IS NOT NULL AND json_extract(data, '$.quality.quality') LIKE '%-480p'
        AND (json_extract(data, '$.media_info.width') > 854 OR json_extract(data, '$.media_info.height') > 480);
    "#,
    r#"
    -- The people who play are the people who use the web app: each signs in to it as
    -- themselves, and whether they run Spool is theirs to have or not. The app's own password
    -- goes. Where nobody had one of their own it becomes the first person's, so a Spool that
    -- asked for a password still does.
    -- Only someone who may sign in counts: one turned away is left as they are.
    ALTER TABLE accounts ADD COLUMN manages INTEGER NOT NULL DEFAULT 0;
    INSERT INTO accounts(name, password, created_at)
        SELECT CASE WHEN EXISTS (SELECT 1 FROM accounts WHERE name = 'Spool' COLLATE NOCASE) THEN 'Spool ' || CAST(strftime('%s','now') AS INTEGER) ELSE 'Spool' END,
            json_extract(value, '$.password'), CAST(strftime('%s','now') AS INTEGER) FROM settings
        WHERE key = 'general' AND COALESCE(json_extract(value, '$.password'), '') != '' AND NOT EXISTS (SELECT 1 FROM accounts WHERE enabled);
    UPDATE accounts SET password = (SELECT json_extract(value, '$.password') FROM settings WHERE key = 'general')
        WHERE id = (SELECT MIN(id) FROM accounts WHERE enabled)
        AND NOT EXISTS (SELECT 1 FROM accounts WHERE enabled AND password != '')
        AND COALESCE((SELECT json_extract(value, '$.password') FROM settings WHERE key = 'general'), '') != '';
    -- Whoever may sign in with a password runs Spool, as they could before; with nobody
    -- having one, everybody does, as anybody could.
    UPDATE accounts SET manages = 1 WHERE enabled AND password != '';
    UPDATE accounts SET manages = 1 WHERE enabled AND NOT EXISTS (SELECT 1 FROM accounts WHERE enabled AND manages);
    UPDATE settings SET value = json_remove(value, '$.password') WHERE key = 'general';
    -- A browser signed in before was nobody in particular; it signs in again as someone.
    DELETE FROM settings WHERE key = 'sessions';
    "#,
    r#"
    -- Clips cut from films and episodes. One outlives the title it was cut from. A clip's
    -- number is never given to another, so nothing still finishing one touches the next.
    CREATE TABLE clips (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        title_id INTEGER REFERENCES titles(id) ON DELETE SET NULL,
        episode_id INTEGER REFERENCES episodes(id) ON DELETE SET NULL,
        account_id INTEGER REFERENCES accounts(id) ON DELETE SET NULL,
        created_at INTEGER NOT NULL,
        data TEXT NOT NULL
    );
    "#,
    r#"
    -- Download links are kept without the indexer's key, which is put back only to fetch.
    -- The key may stand as it is or encoded for a URL; keys use letters, digits and at most
    -- the three marks of base64 that encoding changes.
    CREATE TEMP TABLE link_keys AS SELECT id,
        json_extract(data, '$.api_key') AS raw,
        replace(replace(replace(json_extract(data, '$.api_key'), '+', '%2B'), '/', '%2F'), '=', '%3D') AS encoded
        FROM indexers WHERE length(COALESCE(json_extract(data, '$.api_key'), '')) >= 8;
    UPDATE acquisitions SET data = json_set(data, '$.release.link',
            (SELECT replace(replace(json_extract(acquisitions.data, '$.release.link'), k.raw, '{apikey}'), k.encoded, '{apikey}') FROM link_keys k WHERE k.id = json_extract(acquisitions.data, '$.release.indexer_id')))
        WHERE json_type(data, '$.release.link') = 'text' AND json_extract(data, '$.release.indexer_id') IN (SELECT id FROM link_keys);
    UPDATE decisions SET data = json_set(data, '$.release.link',
            (SELECT replace(replace(json_extract(decisions.data, '$.release.link'), k.raw, '{apikey}'), k.encoded, '{apikey}') FROM link_keys k WHERE k.id = json_extract(decisions.data, '$.release.indexer_id')))
        WHERE json_type(data, '$.release.link') = 'text' AND json_extract(data, '$.release.indexer_id') IN (SELECT id FROM link_keys);
    DROP TABLE link_keys;
    "#,
    r#"
    -- What is said in a clip is now put back into sentences: worked out again, from the
    -- index, for every clip whose film or episode is still in the library.
    UPDATE clips SET data = json_remove(data, '$.said') WHERE title_id IS NOT NULL;
    "#,
    r#"
    -- Books, each a work in Open Library's catalogue, wanted or got. See books/mod.rs.
    CREATE TABLE books (
        id INTEGER PRIMARY KEY,
        ol_work TEXT NOT NULL UNIQUE,
        state TEXT NOT NULL,
        added_at INTEGER NOT NULL,
        data TEXT NOT NULL
    );
    "#,
    r#"
    -- Music: the albums in the locations' music folders, and what people do with them. See
    -- music/mod.rs.
    CREATE TABLE music_artists (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL,
        key TEXT NOT NULL UNIQUE
    );
    CREATE TABLE music_albums (
        id INTEGER PRIMARY KEY,
        folder TEXT NOT NULL UNIQUE,
        artist_id INTEGER NOT NULL,
        title TEXT NOT NULL,
        year INTEGER NOT NULL DEFAULT 0,
        genre TEXT NOT NULL DEFAULT '',
        cover TEXT NOT NULL DEFAULT '',
        added_at INTEGER NOT NULL,
        mbid TEXT NOT NULL DEFAULT ''
    );
    CREATE TABLE music_tracks (
        id INTEGER PRIMARY KEY,
        album_id INTEGER NOT NULL,
        path TEXT NOT NULL UNIQUE,
        title TEXT NOT NULL,
        artist TEXT NOT NULL,
        track INTEGER NOT NULL,
        disc INTEGER NOT NULL,
        year INTEGER NOT NULL,
        genre TEXT NOT NULL,
        seconds REAL NOT NULL,
        size INTEGER NOT NULL,
        mtime INTEGER NOT NULL,
        suffix TEXT NOT NULL,
        bitrate INTEGER NOT NULL,
        sample_rate INTEGER NOT NULL,
        bit_depth INTEGER NOT NULL,
        channels INTEGER NOT NULL,
        added_at INTEGER NOT NULL
    );
    CREATE INDEX music_tracks_album ON music_tracks(album_id);
    CREATE TABLE music_marks (
        account_id INTEGER NOT NULL,
        item TEXT NOT NULL,
        starred_at INTEGER NOT NULL DEFAULT 0,
        rating INTEGER NOT NULL DEFAULT 0,
        plays INTEGER NOT NULL DEFAULT 0,
        played_at INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (account_id, item)
    );
    CREATE TABLE music_playlists (
        id INTEGER PRIMARY KEY,
        account_id INTEGER NOT NULL,
        name TEXT NOT NULL,
        comment TEXT NOT NULL DEFAULT '',
        public INTEGER NOT NULL DEFAULT 0,
        tracks TEXT NOT NULL DEFAULT '[]',
        created_at INTEGER NOT NULL,
        changed_at INTEGER NOT NULL
    );
    "#,
    r#"
    -- Music ids are never given out twice, so a star, a play or a playlist kept by a player
    -- never comes to mean another track; and each track keeps what its tags say of its album,
    -- so an album is named the same whichever of its files were read last. Nothing had been
    -- read into these tables yet.
    DROP TABLE music_tracks;
    DROP TABLE music_albums;
    DROP TABLE music_artists;
    DROP TABLE music_marks;
    DROP TABLE music_playlists;
    CREATE TABLE music_artists (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL,
        key TEXT NOT NULL UNIQUE
    );
    CREATE TABLE music_albums (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        folder TEXT NOT NULL UNIQUE,
        artist_id INTEGER NOT NULL,
        title TEXT NOT NULL,
        year INTEGER NOT NULL DEFAULT 0,
        genre TEXT NOT NULL DEFAULT '',
        cover TEXT NOT NULL DEFAULT '',
        added_at INTEGER NOT NULL,
        mbid TEXT NOT NULL DEFAULT ''
    );
    CREATE TABLE music_tracks (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        album_id INTEGER NOT NULL,
        path TEXT NOT NULL UNIQUE,
        title TEXT NOT NULL,
        artist TEXT NOT NULL,
        track INTEGER NOT NULL,
        disc INTEGER NOT NULL,
        year INTEGER NOT NULL,
        genre TEXT NOT NULL,
        seconds REAL NOT NULL,
        size INTEGER NOT NULL,
        mtime INTEGER NOT NULL,
        suffix TEXT NOT NULL,
        bitrate INTEGER NOT NULL,
        sample_rate INTEGER NOT NULL,
        bit_depth INTEGER NOT NULL,
        channels INTEGER NOT NULL,
        added_at INTEGER NOT NULL,
        album_tag TEXT NOT NULL DEFAULT '',
        album_artist_tag TEXT NOT NULL DEFAULT '',
        mb_album_tag TEXT NOT NULL DEFAULT ''
    );
    CREATE INDEX music_tracks_album ON music_tracks(album_id);
    CREATE TABLE music_marks (
        account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
        item TEXT NOT NULL,
        starred_at INTEGER NOT NULL DEFAULT 0,
        rating INTEGER NOT NULL DEFAULT 0,
        plays INTEGER NOT NULL DEFAULT 0,
        played_at INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (account_id, item)
    );
    CREATE TABLE music_playlists (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        comment TEXT NOT NULL DEFAULT '',
        public INTEGER NOT NULL DEFAULT 0,
        tracks TEXT NOT NULL DEFAULT '[]',
        created_at INTEGER NOT NULL,
        changed_at INTEGER NOT NULL
    );
    "#,
    r#"
    -- Albums wanted, each a release group in MusicBrainz. See music/want.rs.
    CREATE TABLE music_wants (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        mbid TEXT NOT NULL UNIQUE,
        state TEXT NOT NULL,
        added_at INTEGER NOT NULL,
        data TEXT NOT NULL
    );
    "#,
    r#"
    -- Where each person is in each audiobook, and how fast they listen. See books/audio.rs.
    CREATE TABLE listening (
        account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
        book_id INTEGER NOT NULL,
        position REAL NOT NULL DEFAULT 0,
        rate REAL NOT NULL DEFAULT 1,
        updated_at INTEGER NOT NULL,
        PRIMARY KEY (account_id, book_id)
    );
    "#,
    r#"
    -- Videos from YouTube and other sites, asked for by their links; see videos/mod.rs. And
    -- lists on Letterboxd followed, each film on them added; see lists.rs.
    CREATE TABLE videos (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        key TEXT NOT NULL UNIQUE,
        state TEXT NOT NULL,
        added_at INTEGER NOT NULL,
        data TEXT NOT NULL
    );
    CREATE TABLE lists (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        url TEXT NOT NULL UNIQUE,
        added_at INTEGER NOT NULL,
        data TEXT NOT NULL
    );
    CREATE TABLE letterboxd_films (
        slug TEXT PRIMARY KEY,
        tmdb_id INTEGER,
        kind TEXT NOT NULL DEFAULT 'movie',
        checked_at INTEGER NOT NULL
    );
    "#,
    r#"
    -- The keys that let other programs in are kept apart from the settings, and what used to
    -- be settings and is now fixed (see settings::fixed) is let go.
    INSERT INTO settings(key, value)
        SELECT 'access', json_object('api_key', COALESCE(json_extract(value, '$.api_key'), ''), 'mcp_read_key', COALESCE(json_extract(value, '$.mcp_read_key'), ''))
        FROM settings WHERE key = 'general'
        ON CONFLICT(key) DO NOTHING;
    UPDATE settings SET value = json_remove(value, '$.api_key', '$.mcp_read_key', '$.recycle_days', '$.retention_days', '$.proper_policy',
        '$.rss_interval_minutes', '$.backlog_batch', '$.backlog_interval_minutes', '$.ffprobe_path', '$.opensubtitles_url', '$.players_port',
        '$.space_wait_gb', '$.direct_unpack', '$.post_parallel', '$.archive_runner_ups') WHERE key = 'general';
    DELETE FROM settings WHERE key = 'size_limits';
    "#,
    r#"
    -- Shadow mode becomes a pause that keeps its promise: a Spool in shadow mode (the old
    -- default, so also one that never said) is paused, and an active one is not.
    UPDATE settings SET value = json_remove(json_set(value, '$.paused', json(CASE json_extract(value, '$.mode') WHEN 'active' THEN 'false' ELSE 'true' END)), '$.mode') WHERE key = 'general';
    "#,
    r#"
    -- The main location is one of the locations, the first with id 0, rather than folders of
    -- its own beside them. Its name was its disk's, or Library.
    UPDATE settings SET value = json_remove(json_set(value, '$.locations', json_insert(COALESCE(json_extract(value, '$.locations'), json('[]')), '$[#]', json_object(
            'id', 0,
            'name', COALESCE(NULLIF(replace(rtrim(COALESCE(json_extract(value, '$.required_volume'), ''), '/'), rtrim(rtrim(COALESCE(json_extract(value, '$.required_volume'), ''), '/'), replace(rtrim(COALESCE(json_extract(value, '$.required_volume'), ''), '/'), '/', '')), ''), ''), 'Library'),
            'movie_root', COALESCE(json_extract(value, '$.movie_root'), ''),
            'series_root', COALESCE(json_extract(value, '$.series_root'), ''),
            'music_root', COALESCE(json_extract(value, '$.music_root'), ''),
            'audiobook_root', COALESCE(json_extract(value, '$.audiobook_root'), ''),
            'video_root', COALESCE(json_extract(value, '$.video_root'), ''),
            'volume', COALESCE(json_extract(value, '$.required_volume'), ''),
            'manage', json('true'),
            'movie_profile', 0,
            'series_profile', 0))),
        '$.movie_root', '$.series_root', '$.music_root', '$.audiobook_root', '$.video_root', '$.required_volume')
        WHERE key = 'general';
    "#,
    r#"
    -- A book is known by its Open Library work, or, when Open Library has none of its own, by
    -- the file it was added from, as md5:<hash>.
    ALTER TABLE books RENAME COLUMN ol_work TO key;
    "#,
    r#"
    -- Videos and clips given a link that plays them for anyone. See shares.rs.
    CREATE TABLE shares (
        id INTEGER PRIMARY KEY,
        token TEXT NOT NULL UNIQUE,
        data TEXT NOT NULL
    );
    "#,
    r#"
    -- What was deleted or replaced and can be put back. See recycled.rs.
    CREATE TABLE recycled (
        id INTEGER PRIMARY KEY,
        batch INTEGER NOT NULL,
        ts INTEGER NOT NULL,
        why TEXT NOT NULL,
        title_id INTEGER,
        name TEXT NOT NULL,
        kept TEXT NOT NULL,
        size INTEGER NOT NULL DEFAULT 0,
        monitored INTEGER NOT NULL DEFAULT 0,
        data TEXT NOT NULL
    );
    CREATE INDEX recycled_batch ON recycled(batch);
    "#,
];

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        // The database holds indexer keys and usenet passwords.
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Self::init(conn)
    }

    pub fn memory() -> Result<Db> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Db> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        anyhow::ensure!(version as usize <= MIGRATIONS.len(), "this library was last used by a newer Spool than this one, which cannot read it. Install the newer one again, or put back the copy it wrote under backups before it changed the database");
        // A new database has nothing to keep, and one in memory nowhere to keep it.
        if let Some(at) = conn.path().filter(|p| version > 0 && (version as usize) < MIGRATIONS.len() && !p.is_empty()) {
            let dir = Path::new(at).with_file_name("backups");
            std::fs::create_dir_all(&dir)?;
            copy_to(&conn, &dir.join(format!("before-upgrade-{version}.sqlite"))).context("the database is to be upgraded, and could not be copied first; there may be no room on the disk")?;
        }
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            conn.execute_batch(&format!("BEGIN; {sql} PRAGMA user_version = {}; COMMIT;", i + 1)).with_context(|| format!("migration {}", i + 1))?;
        }
        Ok(Db(Arc::new(Mutex::new(conn))))
    }

    /// Run a closure with the connection. Keep it short: every caller shares one connection.
    pub fn with<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T> {
        let conn = self.0.lock();
        Ok(f(&conn)?)
    }

    /// Run a closure inside a transaction; an error rolls everything back.
    pub fn tx<T>(&self, f: impl FnOnce(&rusqlite::Transaction) -> Result<T>) -> Result<T> {
        let mut conn = self.0.lock();
        let tx = conn.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    pub fn get_setting<T: DeserializeOwned + Default>(&self, key: &str) -> T {
        self.with(|c| c.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get::<_, String>(0)).optional())
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default()
    }

    /// A setting, None when it was never saved, or an error when what was saved cannot be read.
    pub fn get_setting_checked<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let raw = self.with(|c| c.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get::<_, String>(0)).optional())?;
        raw.map(|v| serde_json::from_str(&v).with_context(|| format!("the saved {key} settings"))).transpose()
    }

    /// The folders of some titles with files that are kept under a library folder.
    pub fn folders_with_files(&self, root: &str) -> Result<Vec<String>> {
        let under = format!("{}/", root.trim_end_matches('/'));
        self.with(|c| {
            let mut s = c.prepare("SELECT path FROM titles t WHERE substr(path, 1, length(?1)) = ?1 AND EXISTS (SELECT 1 FROM files f WHERE f.title_id = t.id) ORDER BY id DESC LIMIT 200")?;
            let rows = s.query_map([&under], |r| r.get(0))?;
            rows.collect()
        })
    }

    pub fn set_setting<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        let v = serde_json::to_string(value)?;
        self.with(|c| c.execute("INSERT INTO settings(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![key, v]))?;
        Ok(())
    }

    /// Write a consistent copy of the database to `dest`, readable by this user alone: it
    /// holds every key and password the database does.
    pub fn backup(&self, dest: &Path) -> Result<()> {
        copy_to(&self.0.lock(), dest)
    }
}

fn copy_to(conn: &Connection, dest: &Path) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let _ = std::fs::remove_file(dest);
    // Made empty and private first, so the copy is never readable by others even for a moment.
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(dest)?;
    conn.execute("VACUUM INTO ?1", [dest.to_string_lossy()])?;
    Ok(())
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn json<T: DeserializeOwned>(s: String) -> rusqlite::Result<T> {
    serde_json::from_str(&s).map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_is_copied_before_it_is_upgraded_and_a_newer_one_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("spool.db");
        let backups = dir.path().join("backups");
        // As a Spool one step behind left it.
        let old = MIGRATIONS.len() - 1;
        let conn = Connection::open(&at).unwrap();
        for sql in &MIGRATIONS[..old] {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute_batch(&format!("INSERT INTO settings(key, value) VALUES ('kept', '1'); PRAGMA user_version = {old};")).unwrap();
        drop(conn);
        let version = |p: &Path| Connection::open(p).unwrap().query_row("PRAGMA user_version", [], |r| r.get::<_, usize>(0)).unwrap();
        assert_eq!(Db::open(&at).unwrap().get_setting::<i64>("kept"), 1);
        let copy = backups.join(format!("before-upgrade-{old}.sqlite"));
        assert_eq!((version(&at), version(&copy)), (MIGRATIONS.len(), old));

        // Nothing to upgrade, nothing copied.
        std::fs::remove_file(&copy).unwrap();
        Db::open(&at).unwrap();
        assert!(!copy.exists());

        Connection::open(&at).unwrap().execute_batch(&format!("PRAGMA user_version = {};", MIGRATIONS.len() + 1)).unwrap();
        assert!(Db::open(&at).err().unwrap().to_string().contains("newer Spool"));
    }
}
