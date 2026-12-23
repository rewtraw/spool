# Contributing

Reports of what went wrong, above all while setting up, are as welcome as code.

**A problem:** say what you did, what you expected and what happened, how Spool is run (Docker, Unraid, macOS), and its version, at the foot of Activity, Upkeep. The log helps: `docker logs spool`. Take keys, passwords and the names of indexers out of it first.

**A change:** for anything larger than a fix, open an issue first, so that nobody writes something that does not fit.

```sh
(cd web && bun install && bun run build)      # the server embeds web/dist
cargo test --workspace                        # needs par2, 7zz, ffmpeg and ffprobe
(cd web && bun run check)
cargo run -p spool -- --data-dir /tmp/spool demo /tmp/films    # something to look at
```

The guides on the website are made from `docs/*.md` with `cd web && bun run docs`; run it after changing one.

[How Spool is put together](docs/architecture.md) says where things are. Spool is for Usenet, and has no other way to download. Something else to download from can be built as a module, outside this repository: see `crates/spool/src/modules.rs`.

Contributions are under the project's licence, the GPL, version 3 or later.
