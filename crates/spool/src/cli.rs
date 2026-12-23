//! The command line.

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use crate::app::App;
use crate::db::Db;
use crate::modules::Modules;
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "spool", version, about = "Finds, downloads and organizes movies and television")]
struct Cli {
    /// Where Spool keeps its database, logs and backups.
    #[arg(long, global = true, env = "SPOOL_DATA_DIR")]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the service.
    Serve {
        #[arg(long, default_value = "0.0.0.0:7979", env = "SPOOL_BIND")]
        bind: String,
    },
    /// Import settings and catalog from Radarr, Sonarr and SABnzbd. Safe to run again.
    Migrate {
        #[arg(long)]
        radarr_url: Option<String>,
        #[arg(long, env = "RADARR_KEY")]
        radarr_key: Option<String>,
        #[arg(long)]
        sonarr_url: Option<String>,
        #[arg(long, env = "SONARR_KEY")]
        sonarr_key: Option<String>,
        /// Copy of radarr.db, for the indexer keys and Plex token the API hides.
        #[arg(long)]
        radarr_db: Option<PathBuf>,
        #[arg(long)]
        sonarr_db: Option<PathBuf>,
        /// Copy of sabnzbd.ini, for the usenet servers.
        #[arg(long)]
        sab_ini: Option<PathBuf>,
        /// Container path to host path, as FROM=TO. Repeatable.
        #[arg(long = "map")]
        map: Vec<String>,
    },
    /// Compare where every library file is with where Spool would put it.
    CheckPaths,
    /// Run as a helper on the machine that holds the disks: download, unpack and file there,
    /// as told by a Spool elsewhere. Linked to that Spool by SPOOL_HELPER_KEY, or with a
    /// code when it has none (SPOOL_LINK_CODE, or one it prints). Told what it may touch by
    /// SPOOL_HELPER_ROOTS, SPOOL_HELPER_READ_ROOTS and SPOOL_HELPER_DOWNLOADS.
    Helper {
        #[arg(long, default_value = "0.0.0.0:7979", env = "SPOOL_BIND")]
        bind: String,
    },
    /// Lay out a made-up library under a folder and record it, to look at. Give it a data
    /// folder of its own with --data-dir.
    Demo { folder: PathBuf },
    /// Check a subtitle file against a video's speech: is it in time, and if not, by how much.
    CheckSubtitles {
        video: PathBuf,
        subtitles: PathBuf,
        /// Write the corrected times back to the subtitle file.
        #[arg(long)]
        fix: bool,
    },
    /// Compare Spool's reading of releases with Radarr's and Sonarr's grab history.
    ShadowReport {
        #[arg(long)]
        radarr_url: Option<String>,
        #[arg(long, env = "RADARR_KEY")]
        radarr_key: Option<String>,
        #[arg(long)]
        sonarr_url: Option<String>,
        #[arg(long, env = "SONARR_KEY")]
        sonarr_key: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Download one NZB with the built-in engine, outside the library. For testing and benchmarks.
    Download {
        nzb: PathBuf,
        /// Folder for the working and finished files.
        #[arg(long)]
        out: PathBuf,
    },
    /// Cut a clip of any video, with a file of subtitles drawn in as Spool draws them in clips.
    Clip {
        video: PathBuf,
        /// Where the clip starts: "1:05", "65", "1m5s". The start of the video when not given.
        #[arg(long, default_value = "0")]
        from: String,
        /// Where it ends, written the same way. The end of the video when not given.
        #[arg(long)]
        to: Option<String>,
        /// A subtitle file (SRT), timed against the whole video.
        #[arg(long)]
        subs: Option<PathBuf>,
        /// The clip made. Beside the video, as "<name> clip.mp4", when not given.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Write a consistent copy of the database.
    Backup { dest: PathBuf },
    /// On a helper: forget the Spool it was linked to, so that it can be linked again with a
    /// code. For when that Spool is gone; otherwise unlink it there.
    Relink,
    /// Give someone a new password, for when it has been forgotten, and say what it is.
    Password {
        /// The name they sign in with. Left out, the names there are are listed.
        name: Option<String>,
    },
    /// Pause Spool: nothing is searched for or fetched by itself, and downloads wait.
    Pause,
    /// Set Spool going again.
    Resume,
}

fn data_dir(cli: &Cli) -> PathBuf {
    cli.data_dir.clone().unwrap_or_else(crate::app::default_data_dir)
}

/// Standard output, and a file as well when Spool keeps its own log.
#[derive(Clone)]
struct LogWriter(Option<std::sync::Arc<std::sync::Mutex<std::fs::File>>>);

impl std::io::Write for LogWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Some(f) = &self.0 {
            if let Ok(mut f) = f.lock() {
                let _ = f.write_all(buf);
            }
        }
        std::io::stdout().write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        std::io::stdout().flush()
    }
}

/// Where the service writes its own log, if it should. On macOS the LaunchAgent already sends
/// standard output to a file; elsewhere (systemd, a container) nothing does, and the log reader
/// behind the MCP `logs` tool needs one.
fn own_log_file(cli: &Cli) -> Option<std::fs::File> {
    if !matches!(cli.command, Command::Serve { .. }) {
        return None;
    }
    let path = crate::app::own_log_path(&data_dir(cli))?;
    std::fs::create_dir_all(path.parent()?).ok()?;
    // One generation of history is plenty for looking into a recent problem.
    if std::fs::metadata(&path).map(|m| m.len() > 20 << 20).unwrap_or(false) {
        let _ = std::fs::rename(&path, path.with_extension("log.1"));
    }
    std::fs::OpenOptions::new().create(true).append(true).open(path).ok()
}

fn pair(url: Option<String>, key: Option<String>) -> Option<(String, String)> {
    match (url, key) {
        (Some(u), Some(k)) => Some((u, k)),
        _ => None,
    }
}

/// A service started by launchd may have 256 files open at once, which downloads, players and
/// a module at work can pass. Ask for more, up to what the system allows.
fn more_open_files() {
    let mut l = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: getrlimit and setrlimit only read and write the struct passed.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut l) == 0 && l.rlim_cur < 10240 {
            l.rlim_cur = l.rlim_max.min(10240);
            if libc::setrlimit(libc::RLIMIT_NOFILE, &l) != 0 {
                tracing::warn!("could not raise the number of files Spool may have open");
            }
        }
    }
}

/// Run Spool from the command line, with the modules it was built with (see
/// [`crate::modules`]).
pub fn run(modules: Modules) -> Result<()> {
    let cli = Cli::parse();
    crate::user::settle(&data_dir(&cli))?;
    tokio::runtime::Builder::new_multi_thread().enable_all().build()?.block_on(command(cli, modules))
}

async fn command(cli: Cli, modules: Modules) -> Result<()> {
    let log = LogWriter(own_log_file(&cli).map(|f| std::sync::Arc::new(std::sync::Mutex::new(f))));
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into())).with_target(false).with_writer(move || log.clone()).init();
    more_open_files();
    let dir = data_dir(&cli);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    // Clipping a file outside the library needs no catalogue.
    if let Command::Clip { video, from, to, subs, out } = &cli.command {
        let time = |t: &str| crate::clips::read_time(&serde_json::Value::String(t.to_string()));
        let start = time(from)?;
        let end = match to {
            Some(t) => time(t)?,
            None => f64::INFINITY,
        };
        if end <= start {
            anyhow::bail!("--to must come after --from");
        }
        let out = out.clone().unwrap_or_else(|| video.with_file_name(format!("{} clip.mp4", video.file_stem().unwrap_or_default().to_string_lossy())));
        crate::clips::clip_file(video, &out, start, end - start, subs.as_deref()).await?;
        println!("Made {}", out.display());
        return Ok(());
    }
    // A helper keeps no catalogue, so it opens no database.
    if let Command::Helper { bind } = &cli.command {
        return crate::helper::serve(bind, &dir, crate::helper::Conf::from_env()?).await;
    }
    if let Command::Relink = &cli.command {
        let kept = dir.join("link.json");
        if !kept.exists() {
            anyhow::bail!("this helper is not linked with a code: there is no {}", kept.display());
        }
        std::fs::remove_file(&kept)?;
        println!("The link is forgotten. Restart the helper now, and it prints a new code in its log.");
        return Ok(());
    }
    let at = dir.join("spool.db");
    let db = match (Db::open(&at), crate::user::whose(&at)) {
        (Err(e), Some(why)) => return Err(e.context(why)),
        (db, _) => db?,
    };

    match cli.command {
        Command::Helper { .. } | Command::Clip { .. } | Command::Relink => unreachable!("handled above"),
        Command::Serve { bind } => {
            let app = App::start_with_modules(&dir, db, None, modules).await?;
            app.first_profiles()?;
            // Ask for access to the media volume now, so any consent prompt appears at startup
            // rather than in the middle of the first import.
            let _ = app.volume_ok();
            let recovered = if app.volume_ok() { app.recover()? } else { 0 };
            if recovered > 0 {
                tracing::info!(recovered, "finished imports interrupted by the last shutdown");
            }
            app.resume_moves().await;
            app.resume_compacts();
            app.resume_clips();
            app.resume_shares();
            if std::env::var_os("SPOOL_NO_SCHEDULER").is_none() {
                app.spawn_scheduler();
                app.spawn_dialogue();
                app.spawn_videos();
            }
            let listener = tokio::net::TcpListener::bind(&bind).await.with_context(|| format!("binding {bind}"))?;
            let _ = app.port.set(listener.local_addr()?.port());
            // Players get their own port, on the same interface as the web app.
            crate::jellyfin::spawn(app.clone(), bind.rsplit_once(':').map(|(host, _)| host.trim_matches(['[', ']']).to_string()).unwrap_or_else(|| "0.0.0.0".into()));
            crate::shares::spawn(app.clone());
            tracing::info!(%bind, paused = app.paused(), data = %dir.display(), "Spool is running");
            let engine = app.engine.clone();
            let stopping = app.clone();
            axum::serve(listener, crate::api::router(app).into_make_service_with_connect_info::<std::net::SocketAddr>())
                .with_graceful_shutdown(async move {
                    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signal handler");
                    tokio::select! {
                        _ = tokio::signal::ctrl_c() => {}
                        _ = term.recv() => {}
                    }
                    tracing::info!("shutting down; saving download progress");
                    stopping.modules.iter().for_each(|m| m.stop());
                    engine.shutdown().await;
                })
                .await?;
        }
        Command::Migrate { radarr_url, radarr_key, sonarr_url, sonarr_key, radarr_db, sonarr_db, sab_ini, map } => {
            let app = App::start(&dir, db).await?;
            let path_map = map.iter().filter_map(|m| m.split_once('=').map(|(a, b)| (a.to_string(), b.to_string()))).collect();
            let report = app.migrate(&crate::migrate::Options { radarr: pair(radarr_url, radarr_key), sonarr: pair(sonarr_url, sonarr_key), radarr_db, sonarr_db, sab_ini, path_map }).await?;
            println!("Imported {} movies, {} series, {} episodes, {} files, {} profiles, {} indexers, {} usenet servers.", report.movies, report.series, report.episodes, report.files, report.profiles, report.indexers, report.servers);
            for n in &report.notes {
                println!("note: {n}");
            }
            if report.unsupported.is_empty() {
                println!("Every setting found has an equivalent in Spool.");
            } else {
                println!("Not carried over ({}):", report.unsupported.len());
                for u in &report.unsupported {
                    println!("  - {u}");
                }
            }
        }
        Command::CheckSubtitles { video, subtitles, fix } => {
            use crate::subs::{decode, parse_srt, retime, write_srt, Reference, Verdict};
            let app = App::start(&dir, db).await?;
            let info = app.probe(&video, "").await.ok().flatten();
            let cues = parse_srt(&decode(&std::fs::read(&subtitles)?));
            let mut reference = Reference::new(&video, info.as_ref().map(|m| m.audio_channels).unwrap_or(2.0), info.as_ref().map(|m| m.runtime_secs).unwrap_or(0.0));
            let r = app.judge_timing(&mut reference, &cues).await;
            println!("Checked against the film's {}.", if r.method == "subtitles" { "own subtitles" } else { "sound" });
            match r.verdict {
                Verdict::InSync => println!("In time with the speech (confidence {}).", r.confidence),
                Verdict::Shifted if r.rate == 1.0 => println!("Out by {:+.2} seconds (confidence {}).", -r.offset, r.confidence),
                Verdict::Shifted => println!("Timed for a different frame rate: times need multiplying by {:.4}, then {:+.2} seconds (confidence {}).", r.rate, r.offset, r.confidence),
                Verdict::NoMatch => println!("Does not line up with this soundtrack anywhere (confidence {}).", r.confidence),
                Verdict::Unsure => println!("Cannot tell (confidence {}).", r.confidence),
            }
            if fix && r.verdict == Verdict::Shifted {
                std::fs::write(&subtitles, write_srt(&retime(&cues, r.rate, r.offset)))?;
                println!("Corrected {}", subtitles.display());
            }
        }
        Command::CheckPaths => {
            let app = App::start(&dir, db).await?;
            let (same, differ) = app.check_paths()?;
            println!("{same} files are exactly where Spool would put them; {} differ.", differ.len());
            for (actual, expected) in &differ {
                println!("  on disk:  {actual}\n  expected: {expected}\n");
            }
            if !differ.is_empty() {
                std::process::exit(1);
            }
        }
        Command::ShadowReport { radarr_url, radarr_key, sonarr_url, sonarr_key, json } => {
            let app = App::start(&dir, db).await?;
            let r = app.shadow_report(pair(radarr_url, radarr_key), pair(sonarr_url, sonarr_key)).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&r)?);
            } else {
                for (name, s) in [("Movies (vs Radarr)", &r.movies), ("Television (vs Sonarr)", &r.tv)] {
                    println!("{name}: {} grabs examined; same title {} (+{} by indexer id), same quality {}; of {} automatic grabs, {} allowed by Spool's profile; {} manual grabs not compared", s.examined, s.same_title, s.matched_by_id, s.same_quality, s.automatic, s.quality_allowed, s.manual);
                    for d in &s.disagreements {
                        println!("  [{}] {}\n      theirs: {}\n      ours:   {}", d.kind, d.release, d.theirs, d.ours);
                    }
                }
                println!("Would have grabbed while shadowing: {}", r.would_grab.len());
                for w in &r.would_grab {
                    println!("  {} {}", w["release"].as_str().unwrap_or(""), w["covers"].as_str().unwrap_or(""));
                }
            }
        }
        Command::Download { nzb, out } => {
            let settings = crate::settings::Settings::new(db);
            let cfg = spool_nntp::EngineConfig { servers: settings.servers(), incomplete_dir: out.join("incomplete"), complete_dir: out.join("complete"), ..Default::default() };
            if cfg.servers.is_empty() {
                anyhow::bail!("no usenet servers are configured");
            }
            let data = std::fs::read(&nzb).with_context(|| format!("reading {}", nzb.display()))?;
            let name = nzb.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "download".into());
            let engine = spool_nntp::Engine::start(cfg).await?;
            let id = engine.add(&data, &name, None)?;
            let started = std::time::Instant::now();
            let mut download_secs = 0.0;
            let mut last_state = String::new();
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                let Some(j) = engine.job(&id) else { anyhow::bail!("the job disappeared") };
                let state = format!("{:?}", j.state);
                if state != last_state {
                    if last_state == "Downloading" {
                        download_secs = started.elapsed().as_secs_f64();
                    }
                    println!("[{:>6.1}s] {state}: {}", started.elapsed().as_secs_f64(), j.message);
                    last_state = state;
                }
                if j.state == spool_nntp::JobState::Downloading {
                    println!("[{:>6.1}s]   {:.1}% at {:.1} MB/s", started.elapsed().as_secs_f64(), j.done_bytes as f64 * 100.0 / j.total_bytes.max(1) as f64, j.speed as f64 / 1048576.0);
                }
                if j.state.is_terminal() {
                    let total = started.elapsed().as_secs_f64();
                    println!("Finished: {:?} in {total:.1}s ({:.1}s downloading, {:.1} MB/s average over {:.0} MB); missing articles {}, damaged {}", j.state, download_secs, j.total_bytes as f64 / 1048576.0 / download_secs.max(0.1), j.total_bytes as f64 / 1048576.0, j.missing_articles, j.damaged_articles);
                    println!("Unpacked while downloading: {}", j.unpacked_directly);
                    if let Some(e) = j.error {
                        println!("Error: {e}");
                    }
                    if let Some(p) = j.output_path {
                        println!("Output: {}", p.display());
                    }
                    break;
                }
            }
        }
        Command::Demo { folder } => {
            let app = App::start(&dir, db).await?;
            app.first_profiles()?;
            let titles = crate::demo::seed(&app, &folder).await?;
            println!("A demonstration library of {titles} titles is under {}", folder.display());
        }
        Command::Backup { dest } => {
            db.backup(&dest)?;
            println!("Wrote {}", dest.display());
        }
        Command::Password { name } => {
            let accounts = db.accounts()?;
            // Without a name, whoever runs Spool, when that is one person.
            let mut running = accounts.iter().filter(|a| a.manages);
            let alone = running.next().filter(|_| running.next().is_none());
            let meant = match name.as_deref() {
                Some(n) => accounts.iter().find(|a| a.name.eq_ignore_ascii_case(n.trim())),
                None => alone,
            };
            let Some(mut who) = meant.cloned() else {
                let names = accounts.iter().map(|a| format!("  {}{}", a.name, if a.manages { " (runs Spool)" } else { "" })).collect::<Vec<_>>().join("\n");
                anyhow::bail!("give the name of someone here, as in: spool password NAME\n{names}");
            };
            let word = crate::settings::new_key()[..16].as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("-");
            (who.password, who.enabled) = (crate::settings::hash_password(&word)?, true);
            db.save_account(&who)?;
            println!("{} can sign in now with the password {word}\nChange it under Settings, People. Players signed in already stay signed in.", who.name);
        }
        command @ (Command::Pause | Command::Resume) => {
            let paused = matches!(command, Command::Pause);
            crate::settings::Settings::new(db).update(|g| {
                g.paused = paused;
                Ok(())
            })?;
            println!("{}", if paused { "Spool is paused. A running Spool pauses its downloads when it next starts." } else { "Spool will run again. A running Spool resumes when it next starts." });
        }
    }
    Ok(())
}
