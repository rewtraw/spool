//! Which user Spool runs as. A container starts as root unless it is told otherwise, and a
//! NAS's files belong to someone else: `PUID` and `PGID` say who, as other containers have it,
//! and Spool becomes that user before it does anything. What it keeps is handed over first, so
//! the user can be changed later. The library is never handed over: whose it is is not
//! Spool's to say.

use anyhow::{anyhow, bail, Context, Result};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

fn number(name: &str) -> Result<Option<u32>> {
    match std::env::var(name).unwrap_or_default().trim() {
        "" => Ok(None),
        n => n.parse().map(Some).map_err(|_| anyhow!("{name} must be a number, as `id` shows it, not {n}")),
    }
}

/// What `UMASK` says: digits as chmod has them, such as 002.
fn mask(given: &str) -> Result<Option<u32>> {
    match given.trim() {
        "" => Ok(None),
        n => u32::from_str_radix(n, 8).ok().filter(|m| *m <= 0o777).map(Some).ok_or_else(|| anyhow!("UMASK must be three digits such as 002, not {n}")),
    }
}

/// Give a folder and what is in it to a user, but nothing mounted inside it, and nothing a
/// link leads to.
fn hand_over(at: &Path, uid: u32, gid: u32, disk: u64) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(at)?;
    if meta.dev() != disk {
        return Ok(());
    }
    if (meta.uid(), meta.gid()) != (uid, gid) {
        std::os::unix::fs::lchown(at, Some(uid), Some(gid))?;
    }
    if meta.is_dir() {
        for e in std::fs::read_dir(at)? {
            hand_over(&e?.path(), uid, gid, disk)?;
        }
    }
    Ok(())
}

/// Become the user the environment names. Done before anything else is, while there is one
/// thread. Without `PUID` and `PGID`, or when not started as root, nothing changes.
pub fn settle(data: &Path) -> Result<()> {
    if let Some(m) = mask(&std::env::var("UMASK").unwrap_or_default())? {
        // SAFETY: umask only sets a number for this process.
        unsafe { libc::umask(m as libc::mode_t) };
    }
    let (uid, gid) = (number("PUID")?, number("PGID")?);
    let Some(uid) = uid.or(gid.map(|_| 0)) else { return Ok(()) };
    let gid = gid.unwrap_or(uid);
    // SAFETY: these take nothing and cannot fail.
    if unsafe { libc::geteuid() } != 0 {
        return Ok(());
    }
    std::fs::create_dir_all(data).with_context(|| format!("creating {}", data.display()))?;
    // Looked through only when what matters in it is someone else's: artwork makes it large.
    let theirs = |p: &Path| std::fs::metadata(p).is_ok_and(|m| (m.uid(), m.gid()) != (uid, gid));
    if theirs(data) || theirs(&data.join("spool.db")) || theirs(&data.join("spool.log")) {
        let disk = std::fs::metadata(data)?.dev();
        hand_over(data, uid, gid, disk).with_context(|| format!("giving {} to user {uid}", data.display()))?;
    }
    // Groups the container was given beside its own, such as one that may use the video
    // hardware, are kept; root's is not.
    let mut groups = vec![0 as libc::gid_t; 256];
    // SAFETY: the list holds as many as is said, and only what was filled in is passed on.
    unsafe {
        let n = libc::getgroups(groups.len() as libc::c_int, groups.as_mut_ptr()).max(0) as usize;
        groups.truncate(n);
        groups.retain(|g| *g != 0 && *g != gid);
        groups.insert(0, gid);
        if libc::setgroups(groups.len() as _, groups.as_ptr()) != 0 || libc::setgid(gid) != 0 || libc::setuid(uid) != 0 {
            bail!("Spool could not become user {uid}, group {gid}: {}", std::io::Error::last_os_error());
        }
    }
    Ok(())
}

/// What to do about a database that cannot be opened because it is someone else's.
pub fn whose(db: &Path) -> Option<String> {
    let folder = db.parent()?;
    let owner = std::fs::metadata(db).or_else(|_| std::fs::metadata(folder)).ok()?;
    // SAFETY: these take nothing and cannot fail.
    let (uid, gid) = unsafe { (libc::geteuid(), libc::getegid()) };
    if uid == 0 || owner.uid() == uid {
        return None;
    }
    Some(format!(
        "{} belongs to user {}, and Spool runs as user {uid}, which may not use it. In a container, take out `user:` and set PUID and PGID to the user who owns the library, and Spool puts this right by itself; or run: chown -R {uid}:{gid} on the folder that is {}",
        db.display(),
        owner.uid(),
        folder.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mask_is_read_as_chmod_has_it() {
        assert_eq!(mask("002").unwrap(), Some(0o002));
        assert_eq!(mask("022").unwrap(), Some(0o022));
        assert_eq!(mask("").unwrap(), None);
        assert!(mask("9").is_err() && mask("7777").is_err() && mask("rw").is_err());
    }
}
