//! Z-Library, for a book that can be had neither from Anna's Archive's servers nor from where
//! its metadata says the file also is. Z-Library is reached through the API its apps use, with
//! an account: Spool signs in with the email and password set in Settings, keeps only the
//! session that gives, and signs in again when that stops working.
//!
//! Z-Library cannot be asked for a file by its MD5, so the book is searched for by title and
//! author, and the file most like the one chosen is taken: the same format, and the same size
//! when there is one, which is nearly always the very file. What comes is the chosen file when
//! its MD5 matches; otherwise the caller checks it is the book before keeping it. An account
//! has a few downloads a day; when they are used up nothing more is asked of it that day.

use super::annas::{download, Failed};
use anyhow::{anyhow, Context, Result};
use serde::Deserialize;
use std::path::Path;
use std::time::Duration;

/// Z-Library's domains, as its apps know them; the first that answers is used.
const DOMAINS: &[&str] = &["https://z-library.ec", "https://z-lib.gd", "https://z-lib.gl", "https://z-lib.by", "https://zlib.bz", "https://z-library.qa", "https://z-library.website"];

#[derive(Clone, Debug, Default)]
pub struct Session {
    /// The email signed in with, so a changed account signs in afresh.
    pub email: String,
    pub domain: String,
    user_id: String,
    user_key: String,
}

/// A file Z-Library has of a book.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hit {
    pub id: String,
    pub hash: String,
    pub title: String,
    pub author: String,
    pub extension: String,
    pub size: u64,
}

/// Why nothing was got.
#[derive(Debug)]
pub enum Refused {
    /// The account's downloads for today are used up.
    Spent,
    /// The email or password was turned down: nothing is tried until they change.
    Account(String),
    /// Anything else; tried again later.
    Other(anyhow::Error),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Spent => write!(f, "today's downloads from Z-Library are used up"),
            Refused::Account(e) => write!(f, "Z-Library turned the account down: {e}"),
            Refused::Other(e) => write!(f, "{e:#}"),
        }
    }
}

impl From<anyhow::Error> for Refused {
    fn from(e: anyhow::Error) -> Self {
        Refused::Other(e)
    }
}

fn request(http: &reqwest::Client, s: Option<&Session>, domain: &str, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
    // Search turns away a request that does not say which app it comes from.
    let mut r = http.request(method, format!("{domain}{path}")).header("source", "android").header(reqwest::header::ACCEPT, "application/json").timeout(Duration::from_secs(40));
    if let Some(s) = s {
        r = r.header("remix-userid", &s.user_id).header("remix-userkey", &s.user_key).header(reqwest::header::COOKIE, format!("remix_userid={}; remix_userkey={}", s.user_id, s.user_key));
    }
    r
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    success: serde_json::Value,
    #[serde(default)]
    error: String,
    #[serde(default)]
    user: serde_json::Value,
    #[serde(default)]
    books: Vec<serde_json::Value>,
    #[serde(default)]
    file: serde_json::Value,
}

impl Answer {
    fn ok(&self) -> bool {
        self.success.as_i64() == Some(1) || self.success.as_bool() == Some(true)
    }
}

async fn answer(r: reqwest::RequestBuilder) -> Result<Answer> {
    let resp = r.send().await.map_err(|e| anyhow!("{}", e.without_url()))?;
    let status = resp.status();
    resp.json::<Answer>().await.map_err(|_| anyhow!("answered {status} with something other than its API"))
}

fn text(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// Sign in, on the first domain that answers.
pub async fn sign_in(http: &reqwest::Client, email: &str, password: &str) -> Result<Session, Refused> {
    let mut away = vec![];
    for domain in DOMAINS {
        let a = match answer(request(http, None, domain, reqwest::Method::POST, "/eapi/user/login").form(&[("email", email), ("password", password)])).await {
            Ok(a) => a,
            Err(e) => {
                away.push(format!("{domain}: {e:#}"));
                continue;
            }
        };
        if !a.ok() {
            return Err(Refused::Account(if a.error.is_empty() { "the sign-in was refused".into() } else { a.error }));
        }
        let user_id = text(&a.user["id"]);
        let user_key = [text(&a.user["remix_userkey"]), text(&a.user["remix_user_key"])].into_iter().find(|k| !k.is_empty()).unwrap_or_default();
        if user_id.is_empty() || user_key.is_empty() {
            return Err(Refused::Other(anyhow!("Z-Library's sign-in gave no session")));
        }
        return Ok(Session { email: email.to_string(), domain: domain.to_string(), user_id, user_key });
    }
    Err(Refused::Other(anyhow!("Z-Library could not be reached: {}", away.join("; "))))
}

/// Z-Library's files of a book, searched for by its title and author, in one format.
pub async fn search(http: &reqwest::Client, s: &Session, query: &str, format: &str) -> Result<Vec<Hit>, Refused> {
    let form = [("message", query), ("limit", "30"), ("extensions[]", format)];
    let a = answer(request(http, Some(s), &s.domain, reqwest::Method::POST, "/eapi/book/search").form(&form)).await?;
    if !a.ok() {
        return Err(refused(&a.error));
    }
    Ok(a.books.iter().map(hit).filter(|h| !h.id.is_empty() && !h.hash.is_empty()).collect())
}

fn hit(v: &serde_json::Value) -> Hit {
    Hit {
        id: text(&v["id"]),
        hash: text(&v["hash"]),
        title: text(&v["title"]),
        author: text(&v["author"]),
        extension: text(&v["extension"]).to_lowercase(),
        size: v["filesize"].as_u64().or_else(|| text(&v["filesize"]).parse().ok()).unwrap_or(0),
    }
}

fn refused(error: &str) -> Refused {
    let lower = error.to_lowercase();
    if lower.contains("limit") || lower.contains("daily") || lower.contains("quota") {
        Refused::Spent
    } else if lower.contains("auth") || lower.contains("login") || lower.contains("log in") {
        Refused::Account(error.to_string())
    } else {
        Refused::Other(anyhow!("Z-Library: {}", if error.is_empty() { "the request was refused" } else { error }))
    }
}

/// The likeliest of Z-Library's files to be the one chosen, of `size` bytes: among those whose
/// title and author are both like the book's, the one of exactly that size, or else the one
/// whose title is likest, and of those the nearest in size. A title alone is not enough: "The
/// Initiation" is near enough to "Initiates of the Flame" in letters to pass for it.
pub fn likeliest<'a>(hits: &'a [Hit], title: &str, author: &str, format: &str, size: u64) -> Option<&'a Hit> {
    use super::text::{author_alike, title_alike};
    hits.iter()
        .filter(|h| h.extension == format && title_alike(title, &h.title) >= 0.75 && author_alike(author, &h.author) >= 0.6)
        .min_by_key(|h| (h.size != size, -((title_alike(title, &h.title) * 20.0).round() as i64), h.size.abs_diff(size)))
}

/// Download a file of Z-Library's into `dest`. It is not checked here: Z-Library's file need
/// not be the very one chosen.
pub async fn fetch(http: &reqwest::Client, s: &Session, h: &Hit, dest: &Path, most: u64) -> Result<(), Refused> {
    let a = answer(request(http, Some(s), &s.domain, reqwest::Method::GET, &format!("/eapi/book/{}/{}/file", h.id, h.hash))).await?;
    if !a.ok() {
        return Err(refused(&a.error));
    }
    let link = [text(&a.file["downloadLink"]), text(&a.file["download_link"])].into_iter().find(|l| !l.is_empty()).ok_or_else(|| Refused::Other(anyhow!("Z-Library gave no link to the file")))?;
    let link = if link.starts_with('/') { format!("{}{link}", s.domain) } else { link };
    let part = dest.with_extension("part");
    let _ = tokio::fs::remove_file(&part).await;
    match download(http, &link, &part, most).await {
        Ok(()) => {}
        Err(Failed::TooLarge) => return Err(Refused::Other(anyhow!("larger than a book should be"))),
        Err(Failed::Now(e)) => return Err(Refused::Other(anyhow!("{e}"))),
    }
    // A page in place of the file: a sign that the day's downloads are used up.
    let head = tokio::fs::read(&part).await.map(|b| b.into_iter().take(512).collect::<Vec<u8>>()).unwrap_or_default();
    let head = String::from_utf8_lossy(&head).to_lowercase();
    if head.contains("<html") || head.contains("<!doctype") {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(if head.contains("limit") { Refused::Spent } else { Refused::Other(anyhow!("Z-Library sent a page, not the file")) });
    }
    tokio::fs::rename(&part, dest).await.context("keeping the file").map_err(Refused::Other)?;
    Ok(())
}

/// A search for a book: its title up to any subtitle, and its first author's last name.
pub fn query(title: &str, author: &str) -> String {
    let t = title.split([':', '(', '[']).next().unwrap_or(title).trim();
    let a = author.split([',', ';', '&']).next().unwrap_or("").split_whitespace().last().unwrap_or("");
    if a.is_empty() {
        t.to_string()
    } else {
        format!("{t} {a}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(title: &str, author: &str, ext: &str, size: u64) -> Hit {
        Hit { id: "1".into(), hash: "a".into(), title: title.into(), author: author.into(), extension: ext.into(), size }
    }

    #[test]
    fn takes_the_same_size_then_the_likest_title_then_the_nearest() {
        let hall = "Manly P. Hall";
        let hits = [h("The Initiates of the Flame", hall, "epub", 553_000), h("The Initiates of the Flame", hall, "epub", 645_000), h("The Initiates of the Flame", hall, "pdf", 645_100), h("Something Else Entirely", hall, "epub", 645_100), h("The Initiation", "Diane Hoh", "epub", 14_000_000)];
        let want = |format, size| likeliest(&hits, "Initiates of the Flame", "Hall, Manly Palmer", format, size).map(|h| h.size);
        assert_eq!(want("epub", 645_000), Some(645_000));
        assert_eq!(want("epub", 600_000), Some(645_000));
        // Nearest in size is another book by another author: not taken.
        assert_eq!(want("epub", 14_551_288), Some(645_000));
        assert_eq!(want("pdf", 1), Some(645_100));
        assert_eq!(likeliest(&hits, "The Sovereign Individual", "James Dale Davidson", "epub", 645_000), None);
    }

    #[test]
    fn a_query_is_the_title_and_a_last_name() {
        assert_eq!(query("The Initiates of the Flame: The Deluxe Edition", "Manly Palmer Hall, Greg Salyer"), "The Initiates of the Flame Hall");
        assert_eq!(query("Psychic Development", ""), "Psychic Development");
    }

    #[test]
    fn a_limit_is_told_from_other_refusals() {
        assert!(matches!(refused("Daily limit reached"), Refused::Spent));
        assert!(matches!(refused("Please login"), Refused::Account(_)));
        assert!(matches!(refused("Book not found"), Refused::Other(_)));
    }
}
