# What is new

Each release has a heading with its number; its notes on GitHub are taken from here. A newer Spool brings the database up to date by itself when it starts, and first writes a copy of it as it was, `backups/before-upgrade-….sqlite` in its data folder. An older Spool then refuses the database; to go back, put that copy in place of `spool.db`, with Spool stopped and `spool.db-wal` and `spool.db-shm` removed.

## 0.1.0-beta.1

The first version for other people to try. Spool finds, downloads, checks and files films, series, music, audiobooks and videos, and plays them on your television, in one app. It has run one household's library every day; now it needs to meet other people's.

**You need** a Usenet provider, a Newznab indexer, a free [TMDB key](https://www.themoviedb.org/settings/api) for films, and a computer or NAS that can run Docker, Intel or ARM. Spool does not use torrents.

### Install it

```sh
curl -O https://raw.githubusercontent.com/rewtraw/spool/main/compose.yaml
# change the lines marked CHANGE: your user, and the folder that holds your media
docker compose up -d
```

Open port 7979 on that machine and make an account at once: until someone does, whoever reaches the address first can. Home then asks for what is left, a card at a time, and tries each before keeping it. [Getting started](https://rewtraw.github.io/spool/guide/getting-started.html) has the steps for Unraid, TrueNAS SCALE and building from source.

### What is in it

- **Finding and downloading.** Films and series from your indexers, with a reason for every release taken or turned down. Downloads are checked, repaired, unpacked, named and filed by Spool itself.
- **Three choices of picture:** Save space, Balanced and Best picture, each with the size to expect.
- **Bringing a library over from Radarr and Sonarr,** from a card on Home. Nothing there or on the disk is changed.
- **Playing.** Infuse and other players that speak to Jellyfin open the library. They use the same address as the web app. Each person has an account and their own watch history, and a page to ask for things from.
- **Careful with disks that come and go.** A share that is not mounted, or a disk that is unplugged, is never taken for an empty library: nothing is written there or downloaded again until it is back.
- **Hard to delete by accident.** Every deletion has an Undo, and a week to change your mind. Deleting many titles asks for their number, a title can be protected, assistants can only delete a few a day, and many files vanishing at once are asked about before they are forgotten.
- **Health.** Everything Spool depends on, whether it works, and what puts it right.
- **Also:** albums and audiobooks, followed channels and lists, subtitles checked against the sound, clips, compact versions, libraries on more than one machine, and an endpoint for AI assistants.

### Know before you start

- This is a beta. Keep a backup of anything you could not replace. Spool backs up its own database every night, not your media.
- It is made for a home network. Do not put it on the open internet without something in front of it.
- Radarr and Sonarr do not hand over their indexers' keys, so each needs its key given again. Usenet servers come over from SABnzbd only with `spool migrate`, on the command line.
- The import from Home has been tested against a stand-in for Radarr and Sonarr, not yet against many real ones. The Unraid template has not been tried on a real Unraid machine. Reports of either are very welcome.
- Files are played as they are; nothing is converted while playing. Infuse is the player it is tried with; tell us how others do.
- Compact versions are made on the video hardware of a Mac. On Linux, Intel and NVIDIA graphics are not used yet, and the processor is slow at it.
- The helper for a NAS is for the adventurous. If Spool can run on the NAS itself, do that.
- A forgotten password is put right with `docker exec -it spool spool password`.
- There is no Mac or Windows app yet. On a Mac, use Docker or build from source.

Tell us what broke or puzzled you at [github.com/rewtraw/spool/issues](https://github.com/rewtraw/spool/issues). What Health says is a good thing to include; look it over first for paths and names you would rather not share.
