<p align="center"><img src="docs/assets/icon.svg" width="72" alt=""></p>
<h1 align="center">Spool</h1>
<p align="center">One service that finds, downloads, verifies and files movies and television.<br>It does the work of Radarr, Sonarr and SABnzbd in a single process with a single queue and a single web app.</p>

> **Spool is for Usenet.** It needs a Usenet provider and a Newznab indexer, both of which usually cost a few dollars a month. It does not use torrents.

![The library](docs/assets/library.png)

## What it does

- **One catalog for movies and series**, with quality profiles, a size target per profile, upgrades, and a recorded reason for every release it accepts or rejects.
- **A built-in Usenet downloader.** NNTP over TLS across several providers, resumable, with PAR2 repair and extraction. Posts packed as uncompressed RAR volumes are unpacked while they download, so they need about half the disk space and no extraction step.
- **Checks before it commits.** A release is sampled on your Usenet servers before downloading; dead posts are skipped. Downloads the disk cannot hold wait instead of starting.
- **An archive of every NZB it fetches**, so something deleted to make room can be downloaded again later, and a search still has something to offer when an indexer is down.
- **Plex aware.** Matches titles to Plex items, links to them, asks Plex to rescan after imports, and knows what has been watched.
- **Disk space as a first-class concern.** Shows what is using space, what has been watched and what could be fetched again, and can replace an oversized file with a smaller copy.
- **Subtitles that are checked, not just fetched.** Keeps the subtitle files a release brings, finds missing ones on OpenSubtitles, and listens to the film to confirm each one is in time with the speech. One that is out by a fixed amount, or timed for a different frame rate, is corrected; one that does not fit is discarded.
- **More than one version of a film**, when you want it: a 4K copy beside a small one, or two cuts. Upgrades replace the main file and leave the others alone.
- **A library in more than one place.** Beside the main folders, Spool can take further locations: another disk, or a share from a NAS mounted on the machine. Each is either managed like the main one or only read, in which case Spool lists and plays what is there and changes nothing. It can look through a location and bring in the films and shows already on it, where they lie. While a location cannot be reached its titles are shown as offline and left alone, so a NAS that is switched off never looks like a library that needs downloading again.
- **Compact versions.** Spool can make a smaller copy of a film or an episode on a Mac's video hardware, or slowly on the processor elsewhere, and keep it beside the original as a version, for playing away from home: a 47 GB disc becomes 5 GB in about ten minutes on an Apple silicon Mac. The original is never touched.
- **A helper on the NAS.** When part of the library is on another machine, a small Spool there downloads, unpacks and files onto its own disks and moves titles between them, told what to do by the one you run. Nothing crosses the network and back, and it works only inside the folders it is given. At home it can hand a film to a player itself, on a ticket for that one film.
- **Knows what else is in a folder.** Trailers, featurettes and other extras, posters and backdrops, theme music and the notes a media server keeps (`.nfo`, `.plexmatch`) are recognised under the names Plex, Jellyfin, Emby and Kodi use. An extra is never taken for the film, so an upgrade replaces the film and nothing else; a poster you put there yourself is the one shown; notes are used to tell what a folder holds; and players are offered the trailers and extras. [docs/local-files.md](docs/local-files.md) lists every name.
- **Collections, and anime handled as anime.** Series of films are grouped by themselves, and so are an anime's series, films, recaps and side stories, using AniList's record of how they relate, with what is missing from the story listed. The library can show each collection as one tile; players get them as collections, and Plex can be given them as tags. AniList also tells Spool when a "film" is really an OVA posted as episodes.
- **Plays on the television.** Spool can answer as a Jellyfin server, so a player such as Infuse on Apple TV browses the library with Spool's posters, cast and details, plays each file as it is, and reports what has been watched. It is found on the local network without typing an address. Off until you turn it on under Settings, People, at the same address as the web app; nothing is transcoded.
- **Bulk actions** across the library, the queue and the disk-space view.
- **An MCP endpoint**, so an AI assistant can look things up, explain why a title has not downloaded, and operate Spool.
- **Careful with your library.** One button pauses everything. It journals every import, keeps replaced files in a recycle folder, and refuses to write when the media volume is not mounted.

<p>
<img src="docs/assets/title.png" width="49%" alt="A title page">
<img src="docs/assets/archive.png" width="49%" alt="The archive">
</p>

## Guides

The guides are at **[rewtraw.github.io/spool/guide](https://rewtraw.github.io/spool/guide/)**, and in [docs/](docs/README.md) as Markdown.

| | |
| --- | --- |
| [Getting started](docs/getting-started.md) | Installing, the first settings, pausing, migrating, running as a service |
| [Your library and what Spool does to it](docs/your-library.md) | What it changes, what it never touches, how to undo things |
| [A library in more than one place](docs/locations.md) | Further disks and NAS shares, managed or only read |
| [Compact versions](docs/compact.md) | Smaller copies made on a Mac's video hardware or by the processor, kept beside the originals |
| [Clips](docs/clips.md) | Moments cut from films and episodes, made to play wherever they are sent, and found by what is said in them |
| [A helper on the machine that holds the disks](docs/helper.md) | Downloading, filing and moving on a NAS's own disks |
| [Playing on a television](docs/players.md) | Infuse and other players that speak to Jellyfin |
| [Collections and anime](docs/collections.md) | Films and series grouped by themselves, on players and in Plex |
| [Beside Plex](docs/plex.md) | What Spool reads from Plex and asks of it |
| [Files Spool recognises](docs/local-files.md) | Trailers, extras, artwork, notes and theme music |
| [AI assistants](docs/assistants.md) · [The HTTP API](docs/api.md) | For programs |
| [How Spool is put together](docs/architecture.md) · [Ideas](docs/ideas.md) | For contributors |

## Status

Spool runs one household's library day to day. It is young, and it is built for a single trusted user on a private network. It runs on macOS and Linux, natively or in a container; the test suite runs on both. It supports Usenet only (no torrents), Newznab indexers, TMDB for movies, and TVmaze for series with TMDB for those TVmaze does not list.

## Getting started

### With Docker

```sh
curl -O https://raw.githubusercontent.com/rewtraw/spool/main/compose.yaml
$EDITOR compose.yaml               # set the user and the path to your media
docker compose up -d               # http://localhost:7979
```

It runs on Intel and ARM machines. To update, `docker compose pull && docker compose up -d`.

The image carries the helper tools Spool calls. Everything Spool keeps lives in `/data`. Mount the library and the downloads folder under one path, so a finished download is moved into the library instead of copied.

On **Unraid**, save [spool.xml](https://github.com/rewtraw/spool/blob/main/deploy/unraid/spool.xml) in `/boot/config/plugins/dockerMan/templates-user/`, then choose Spool under Docker, Add Container.

On **TrueNAS SCALE**, add it as a custom app with the same settings as [compose.yaml](compose.yaml): port 7979, storage for `/data`, your media dataset at `/media`, and the apps user (568) as the user.

### From source

You need Rust, [Bun](https://bun.sh), and the helper tools Spool calls: `par2` for repair, `7zz` for extraction and `ffprobe` and `ffmpeg` for reading media files and checking subtitles.

```sh
brew install par2 sevenzip ffmpeg                # macOS
sudo apt install par2 7zip ffmpeg                # Debian, Ubuntu

git clone https://github.com/rewtraw/spool && cd spool
(cd web && bun install && bun run build)         # the server embeds web/dist
cargo run --release -p spool -- serve            # http://localhost:7979
```

Debian's and Ubuntu's `7zip` cannot open RAR archives. Spool unpacks the common uncompressed kind itself, so most posts are unaffected; for the rest, install 7-Zip from [its own releases](https://github.com/ip7z/7zip/releases), as the container image does.

The first page asks for a name and a password for whoever runs it. Then Home asks for what is left, each on a card that tries it before keeping it: the library's folder, a Usenet provider, an indexer, and a free [TMDB API key](https://www.themoviedb.org/settings/api) for looking up films. Films and shows you already have are brought in from Settings, Storage, with **Look for films and shows**.

Brought over from Radarr and Sonarr, Spool starts paused: it reads the indexer feeds and notes what it would download, and downloads nothing by itself. **Resume** on Activity, or `spool resume`, sets it going once nothing else manages the same folders.

### Coming from Radarr, Sonarr and SABnzbd

A card on a new Spool's Home brings over the titles, profiles and indexers from Radarr and Sonarr, given their addresses and keys. `spool migrate`, on the command line, also brings what they do not hand out: it reads their databases and settings and brings over the catalog, profiles, indexers and Usenet servers. `spool check-paths` then reports whether every existing file is where Spool's naming would put it, and `spool shadow-report` compares how Spool reads past releases with how they were read before. Nothing on disk is moved.

## Command line

```sh
spool serve [--bind 0.0.0.0:7979]   # run the service
spool pause | spool resume          # stop or start doing things by itself
spool migrate ...                   # import from Radarr, Sonarr and SABnzbd
spool check-paths                   # are existing files where Spool would put them?
spool download x.nzb --out DIR      # run one NZB through the engine, outside the library
spool backup DEST                   # write a consistent copy of the database
```

Data lives in `~/Library/Application Support/Spool` on macOS, `~/.local/share/spool` on Linux and `/data` in the container; `--data-dir` or `SPOOL_DATA_DIR` puts it elsewhere. The database holds indexer keys and Usenet passwords and is created readable only by its owner.

## Using it from an AI assistant

Spool serves the [Model Context Protocol](https://modelcontextprotocol.io) at `/mcp`. It always requires a key, which Spool generates on first start; Settings → Connections → AI access copies the command to add it to Claude Code, and can create a second key limited to read-only tools.

```sh
claude mcp add --transport http --scope user spool http://localhost:7979/mcp --header "Authorization: Bearer <key>"
```

Tools cover status, finding and adding titles, searching and choosing releases, managing downloads, the archive, disk space, Plex, logs, and a `diagnose` tool that answers "why has this not downloaded" in one call. Anything that deletes files needs an explicit confirmation.

## Running it as a service

**Linux.** [deploy/spool.service](deploy/spool.service) is a systemd user unit; the steps to install it are at the top of the file.

**macOS.** `deploy/deploy.sh` builds Spool, installs it as a LaunchAgent on a Mac over SSH and restarts it. It reads its settings from the environment or from `deploy/local.env`:

```sh
SPOOL_HOST=my-mac deploy/deploy.sh
```

If the library is on a removable disk, set `SPOOL_SIGN_IDENTITY` to a stable code-signing identity. macOS ties the permission to read a removable disk to the program's signature, and the first read under launchd shows a consent prompt on that Mac's screen. Spool reports that it is waiting for the prompt instead of hanging.

## Development

```sh
cargo test --workspace     # needs ffmpeg, par2 and 7zz for the full suite
(cd web && bun run check)
(cd web && bun run docs)   # after changing a guide in docs/: rebuilds the pages in docs/guide
bun tools/smoke.mjs http://localhost:7979   # opens every page of a running Spool in Chrome and checks it draws
deploy/helper.sh                            # updates the helper on a NAS, if you run one; see docs/helper.md
bun tools/demo.mjs                          # the same on a made-up library with a move under way, which it then cancels and restarts through
```

| Path | What it is |
| --- | --- |
| `crates/spool-core` | Release parsing, quality model, profiles, decisions, naming. No I/O. |
| `crates/spool-nntp` | The Usenet engine. |
| `crates/spool` | The server: catalog, indexers, search and grab, import journal, scheduler, API, MCP, CLI. |
| `web` | The Svelte web app. |
| `tools` | Scripts that generate the ported pattern table and extract upstream test cases. |
| `deploy` | Service files and the macOS install script. |
| `Dockerfile`, `compose.yaml` | The container image and an example of running it. |

The tests run the real application against a fake indexer and a fake Usenet server, end to end. [docs/architecture.md](docs/architecture.md) describes how the pieces fit. [docs/ideas.md](docs/ideas.md) lists what has been thought of and not built.

## Credits and license

Spool is licensed under the [GNU General Public License v3](LICENSE).

Its release-name parsers are ported from [Radarr](https://github.com/Radarr/Radarr) and [Sonarr](https://github.com/Sonarr/Sonarr), and their parser test cases run as Spool's fixtures. Movie details and artwork come from [TMDB](https://www.themoviedb.org); this product uses the TMDB API but is not endorsed or certified by TMDB. Series details come from [TVmaze](https://www.tvmaze.com), and from TMDB for a series TVmaze does not list. Anime formats and relations come from [AniList](https://anilist.co), matched through [Fribb/anime-lists](https://github.com/Fribb/anime-lists).

Spool is a tool for managing a media library. You are responsible for what you use it to download and for complying with the terms of the services you connect it to.
