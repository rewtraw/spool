# Your library and what Spool does to it

This page is for anyone pointing Spool at films and shows they already have. It says how to bring a library in, exactly what Spool changes on disk, what it never touches, and how to get something back.

## The short answer

- While paused, Spool changes nothing on disk by itself; on a location marked as only read it changes nothing at all.
- On a location it manages, Spool adds files, replaces a film or episode with a better copy when the title's profile allows it, and deletes what you tell it to. Replaced and deleted files wait in a recycle folder for seven days.
- It never moves or renames the files already in your library, and never touches trailers, extras, artwork or a media server's notes, with one small exception described [below](#one-exception-files-named-after-the-film).

The real risks are an unwanted upgrade and a folder matched to the wrong film. Both are avoided by bringing titles in unmonitored and looking before you switch things on.

## Bringing in a library you already have

There are three ways in. None of them moves, renames or deletes anything.

| You have | Use | What it does |
| --- | --- | --- |
| Radarr and Sonarr | `spool migrate` | Copies their catalog, profiles, indexers and Usenet servers. Titles keep the monitoring they had. See [Getting started](getting-started.md#coming-from-radarr-sonarr-and-sabnzbd). |
| Plex | Activity, Upkeep, **Track in Spool** | Adds a title Plex has, unmonitored, pointing at the folder Plex plays it from. See [Beside Plex](plex.md). |
| Folders and nothing else | Settings, Storage, **Look for films and shows** on the main folders or a location | Reads each folder's name and any notes inside it, and offers what it recognised for you to add. See [A library in more than one place](locations.md). |

The third way works on the main folders and on further locations alike. Films are recognised only once a TMDB key is set.

## What Spool changes, and when

Everything in this table needs a location Spool manages, and what Spool does by itself waits while it is paused.

| What | When | Where the old file goes |
| --- | --- | --- |
| Creates a title's folder and files a download into it | A monitored title is missing and an acceptable release is found | Nothing is replaced |
| Renames the downloaded file to your naming format | On import, if Naming has "Rename files when importing" on | Nothing is replaced |
| Replaces a film or an episode with a better copy | The title is monitored, its profile allows upgrades, and the file is below the profile's cutoff | Recycle folder |
| Replaces a film or an episode with a release you choose | You press Download on a release, or on a saved release | Recycle folder |
| Keeps a film's release beside the file it has, as another version | You press Keep both on a release, or on a saved release | Nothing is replaced |
| Replaces a file with a smaller copy | You ask for it, with Find smaller copies | Recycle folder |
| Writes subtitle files beside a film | The release brought them, or you set languages under Subtitles | Nothing is replaced |
| Deletes a file | You ask for it: Delete files, or removing a title and choosing to delete its files | Recycle folder |

A title that is not monitored is never searched for, downloaded or upgraded. Removing a title from Spool leaves its files where they are unless you ask otherwise.

## What Spool never does

- **Move or rename files already in the library.** `spool check-paths` only reports where files differ from the naming format.
- **Touch what else is in the folder.** Trailers, featurettes, samples, posters, backdrops, theme music, `.nfo` files and `.plexmatch` are recognised and left alone. An upgrade replaces the film's main file and nothing else. Second versions of a film are left alone too. [Files Spool recognises](local-files.md) lists every name.
- **Write to a location marked as only read.** No downloads, upgrades, renames, subtitles or deletions happen there.
- **Write when the disk is missing.** If the disk named in the settings is not mounted, Spool pauses. It does not create stand-in folders somewhere else.
- **Take a library that has gone away for one that needs downloading again.** Titles on a location that cannot be reached are shown as offline and left alone.

### One exception: files named after the film

Plex, Jellyfin and Kodi attach artwork and notes to a film by name: `Film (1999)-fanart.jpg` and `Film (1999).nfo` belong to `Film (1999).mkv`. When an upgrade gives the film's file a new name, Spool renames those companions to match, so the media server still finds them. It never overwrites a file to do so, and does it only on locations it manages.

## What can go wrong

**An upgrade you did not want.** If a title is monitored and its profile allows upgrades, Spool replaces a file it judges worse than the cutoff. A library you are happy with should come in unmonitored, or on a location that is only read. Monitor titles one at a time, or change the profile so that upgrades are off, before monitoring many.

**A folder matched to the wrong film.** Two films share a name, or a folder is named carelessly. When looking through a location, Spool adds only what it is sure of, lists the rest as unclear for you to choose, and notes when a file runs much longer or shorter than the film it was matched to. A wrong match changes nothing on disk: the title shows the wrong details until you remove it and add the right one. It matters more if the title is monitored, because Spool would then look for the wrong film.

**A file that disappears while its title is monitored.** The library scan notices files added and removed outside Spool. A monitored title whose file has gone from a disk that is there counts as missing, and Spool looks for it again. Stop monitoring a title before deleting its file by hand, or delete it through Spool, which does that for you.

**A film that is posted in episodes.** Some works, short animated series above all, are listed as one film by the film source and posted as their episodes. Each episode's name carries the film's whole title, so a single episode can pass for the film. Spool guards against it three ways: when a film is added it asks the series source whether the same work is listed there as episodes; when a search brings back a run of numbered releases it takes that as the answer; and failing both, the first download is stopped because it is far too short, and the rest are turned down by name. The title's page then offers **Switch to series**, which replaces the film with the series, keeps its monitoring, and files an episode that was already downloaded where it belongs.

**A download that is not the shape its name says.** Spool measures how long each video runs before filing it, and stops to ask when the length contradicts the name. In each case the notice says what it found, and offers Import anyway or Discard and find another.

| What arrives | What Spool does |
| --- | --- |
| A film in parts, all in one release | Files every part, in order. |
| A film in parts, each part a release of its own | Fetches the others with the one it chose, and files them together. |
| One part of a film and no others | Asks. Import anyway keeps it as that part, and the rest can be added beside it. |
| A film under half its length | Asks: it is probably a sample. |
| A film more than twice its length, and over an hour longer | Asks: it may be another film, or several in one file. |
| One episode's file that runs as long as it and the next ones together | Files it as those episodes, when the source gives each one's length and the sum fits. |
| One file named for many episodes but far too short to hold them | Asks, instead of counting them all as present. |
| A whole season run together in one file | Asks, instead of counting the season as complete. |

**Two programs managing one folder.** Stop Radarr and Sonarr before making Spool active. Plex and Jellyfin only read, and can stay.

**An extra taken for the film.** Spool tells extras from the film by the folder and file names media servers use. A featurette with an unmarked name, loose in a film's folder, looks like a second version of the film. It is kept and never replaced, and it is listed on the title's page as a version, where you can see it.

## Getting something back

- **Undo.** Whatever you delete, the message that says so has an Undo. After that, Activity, Recently deleted, lists everything deleted, removed or replaced in the last week, each with a button that puts it back: files, their subtitles, and titles with their episodes.
- **The recycle folder.** That is where those files wait: a `.spool-recycle` folder in the library they came from, or `recycle` in Spool's data folder for books. They are removed after a week. Activity, Space empties it sooner, and what was in it cannot be put back.
- **The import journal.** What an import will move and replace is written down before any file moves. An import interrupted by a restart or a power cut is finished at the next start.
- **The archive.** Spool keeps the NZB of everything it downloads, so a file deleted to make room can be downloaded again while the post is still on Usenet.
- **Backups.** The database is backed up each night into Spool's data folder, and to a second folder if you name one.
- **History.** Every import, replacement and deletion is listed under Activity and on the title's page, with the reason.

## Keeping it safe

- **Protect a title** on its page, or many at once in the library. Its files cannot be deleted or replaced by anyone or anything, upgrades and assistants included, until you take the protection off. Use it for home movies and anything you could not find again.
- **Deleting many titles at once** asks you to type how many. More than ten is many, and so is more than a twentieth of the library.
- **Many files gone at once** are not taken to be gone. If a look through the library finds more than 20 files missing, or files missing from more than 5 titles, Spool keeps them on record, downloads nothing in their place, and asks on the Health page. If they come back, the question goes away by itself.

These guard against slips. They are not a backup: a disk that dies takes its recycle folder with it.

## A careful way in

1. Install Spool and pause it (Activity, **Pause**).
2. Bring the library in by one of the three ways above, unmonitored, or as a location that is only read.
3. Open a few titles. Check the details are right and that the page lists the files you expect, with any extras under "Also in the folder".
4. Run `spool check-paths` to see how your naming compares with Spool's.
5. Add a title you do not have, monitored, and read the verdicts Spool gives its releases.
6. Resume. Monitor more as you come to trust it.
