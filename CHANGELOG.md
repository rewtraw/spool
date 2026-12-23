# What is new

Each release has a heading with its number; its notes on GitHub are taken from here. A newer Spool brings the database up to date by itself when it starts, and first writes a copy of it as it was, `backups/before-upgrade-….sqlite` in its data folder. An older Spool then refuses the database; to go back, put that copy in place of `spool.db`, with Spool stopped and `spool.db-wal` and `spool.db-shm` removed.

## Unreleased

The first release.
