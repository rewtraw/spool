//! The people who play: their accounts, the players each is signed in on, and what they
//! have played.

use super::*;

/// How far back "lately" goes when what someone has watched is added up, in seconds.
const LATELY: i64 = 7 * 24 * 3600;

/// A player's name to this page: something made from its token, which is never handed out.
fn device_name(token: &str) -> String {
    ring::digest::digest(&ring::digest::SHA256, token.as_bytes()).as_ref()[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// Every account, with the players signed in to it, what it is playing now and what it has
/// played in all; and the latest sittings, whoever's they were.
pub(super) async fn accounts(State(app): State<App>) -> R<Value> {
    let (now, playing) = (crate::db::now(), app.playing_now());
    let (devices, totals) = (app.db.devices()?, app.db.play_totals(now - LATELY)?);
    let accounts = app.db.accounts()?;
    let names: HashMap<i64, &str> = accounts.iter().map(|a| (a.id, a.name.as_str())).collect();
    let list: Vec<Value> = accounts
        .iter()
        .map(|a| {
            let on: Vec<Value> = devices.iter().filter(|d| d.account_id == a.id).map(|d| json!({"id": device_name(&d.token), "name": d.name, "client": d.client, "created_at": d.created_at, "seen_at": d.seen_at})).collect();
            json!({
                "id": a.id, "name": a.name, "enabled": a.enabled, "adds": a.adds, "compact_away": a.compact_away, "manages": a.manages, "has_password": !a.password.is_empty(), "created_at": a.created_at,
                "devices": on, "playing": playing.iter().filter(|p| p.account.eq_ignore_ascii_case(&a.name)).collect::<Vec<_>>(),
                "totals": totals.get(&a.id).cloned().unwrap_or_default(),
            })
        })
        .collect();
    let recent: Vec<Value> = app.db.plays(None, 50)?.into_iter().map(|p| json!({"account": names.get(&p.account_id).copied().unwrap_or_default(), "play": p})).collect();
    // What an account held to compact versions would not see away from home: the films and
    // episodes that have none made.
    let (films, episodes) = app.db.without_compact()?;
    Ok(Json(json!({"accounts": list, "recent": recent, "without_compact": {"films": films, "episodes": episodes}})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AccountChange {
    name: Option<String>,
    /// Left out, the password stays as it is; empty, the account has none.
    password: Option<String>,
    enabled: Option<bool>,
    /// Whether what the account asks for is added without waiting.
    adds: Option<bool>,
    /// Whether, away from home, the account is given compact versions and nothing else.
    compact_away: Option<bool>,
    /// Whether the person may change what Spool does.
    manages: Option<bool>,
}

fn named(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 40 {
        return Err(ApiError(StatusCode::BAD_REQUEST, "an account needs a name, of forty letters or fewer".into()));
    }
    Ok(name.to_string())
}

fn hashed(password: &str) -> Result<String, ApiError> {
    Ok(if password.is_empty() { String::new() } else { crate::settings::hash_password(password)? })
}

/// Names are told apart without regard to capitals, as they are when signing in.
fn taken(app: &App, name: &str, but: i64) -> Result<(), ApiError> {
    match app.db.accounts()?.iter().any(|a| a.id != but && a.name.eq_ignore_ascii_case(name)) {
        true => Err(ApiError(StatusCode::CONFLICT, format!("there is already an account called {name}"))),
        false => Ok(()),
    }
}

/// Whoever may change everything has a password, or anyone on the network who knew the name
/// could.
fn has_what_running_it_needs(app: &App, manages: bool, password: &str) -> Result<(), ApiError> {
        let open = app.settings.access().open && !sign_in_required(&app.db.accounts()?);
    match manages && password.is_empty() && !open {
        true => Err(ApiError(StatusCode::CONFLICT, "someone who runs Spool has to have a password".into())),
        false => Ok(()),
    }
}

pub(super) async fn account_add(State(app): State<App>, Json(b): Json<AccountChange>) -> R<Value> {
    let name = named(b.name.as_deref().unwrap_or_default())?;
    has_what_running_it_needs(&app, b.manages == Some(true), b.password.as_deref().unwrap_or_default())?;
    taken(&app, &name, 0)?;
    let id = app.db.add_account(&name, &hashed(b.password.as_deref().unwrap_or_default())?)?;
    if b.manages == Some(true) {
        let mut a = app.db.account(id)?.ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such account".into()))?;
        a.manages = true;
        app.db.save_account(&a)?;
    }
    tracing::info!(account = %name, "someone was added");
    Ok(Json(json!({"id": id})))
}

/// Changes to people are made one at a time, so two at once cannot each find somebody else
/// still running Spool and together leave nobody.
static PEOPLE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Somebody has to be left who can sign in and run Spool, or nobody could set it right again.
fn someone_runs_it(app: &App, changed: Option<&Account>, gone: Option<i64>) -> Result<(), ApiError> {
    let left = app.db.accounts()?.into_iter().filter(|a| Some(a.id) != gone).map(|a| match changed {
        Some(c) if c.id == a.id => c.clone(),
        _ => a,
    });
    match left.into_iter().any(|a| a.enabled && a.manages) {
        true => Ok(()),
        false => Err(ApiError(StatusCode::CONFLICT, "somebody has to be left who runs Spool; let someone else run it first".into())),
    }
}

/// Once Spool is somebody's, a password has to be left: with none, the next to open the page
/// could make it theirs.
fn a_password_is_left(app: &App, changed: Option<&Account>, gone: Option<i64>) -> Result<(), ApiError> {
    let accounts = app.db.accounts()?;
    if app.settings.access().open || !sign_in_required(&accounts) {
        return Ok(());
    }
    let left = accounts.iter().filter(|a| Some(a.id) != gone).map(|a| changed.filter(|c| c.id == a.id).unwrap_or(a)).any(|a| !a.password.is_empty());
    match left {
        true => Ok(()),
        false => Err(ApiError(StatusCode::CONFLICT, "somebody has to have a password, or the next person to open Spool could make it theirs".into())),
    }
}

/// Make a Spool nobody has a password for yet someone's: the first thing a new one asks.
/// Whoever it was used as until now keeps what they have watched.
pub(super) async fn claim(State(app): State<App>, Json(b): Json<Value>) -> Result<Response, ApiError> {
    let name = named(b["name"].as_str().unwrap_or_default())?;
    let password = b["password"].as_str().unwrap_or_default();
    if password.chars().count() < 8 {
        return Err(ApiError(StatusCode::BAD_REQUEST, "a password of eight letters or more, please".into()));
    }
    let hash = hashed(password)?;
    let id = {
        let _one_at_a_time = PEOPLE.lock().unwrap_or_else(|e| e.into_inner());
        let accounts = app.db.accounts()?;
        if sign_in_required(&accounts) {
            return Err(ApiError(StatusCode::CONFLICT, "this Spool is somebody's already: sign in".into()));
        }
        let mine = accounts.iter().find(|a| a.enabled && a.manages).map(|a| a.id);
        taken(&app, &name, mine.unwrap_or(0))?;
        let id = match mine {
            Some(id) => id,
            None => app.db.add_account(&name, "")?,
        };
        let mut a = app.db.account(id)?.ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such account".into()))?;
        (a.name, a.password, a.manages, a.enabled) = (name.clone(), hash, true, true);
        app.db.save_account(&a)?;
        app.db.remove_devices(None, Some(id))?;
        id
    };
    sign_out_everywhere(&app, id, None);
    app.reload_players();
    tracing::info!(account = %name, "Spool has someone to run it");
    Ok(([(header::SET_COOKIE, new_session(&app, id))], Json(json!({"ok": true}))).into_response())
}

/// Let the page where people ask for more know who is asking, when they are signed in here
/// already: what it is given is what signing in there would have given it.
pub(super) async fn asking(State(app): State<App>, who: Option<axum::Extension<Who>>, Json(b): Json<Value>) -> R<Value> {
    let me = Who::of(who).account.map(|id| app.db.account(id)).transpose()?.flatten().ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "nobody is signed in".into()))?;
    let now = crate::db::now();
    let token = crate::settings::new_key()[..32].to_string();
    let name: String = b["device"].as_str().unwrap_or("A browser").chars().take(60).collect();
    app.db.add_device(&crate::models::Device { token: token.clone(), account_id: me.id, name, client: "Spool".into(), created_at: now, seen_at: now })?;
    app.reload_players();
    Ok(Json(json!({"token": token, "name": me.name})))
}

/// Change an account. A new password, or an account that may no longer sign in, signs its
/// players and its browsers out: what they hold was given under what no longer stands. The
/// browser that changed its own password stays in.
pub(super) async fn account_change(State(app): State<App>, headers: HeaderMap, Path(id): Path<i64>, Json(b): Json<AccountChange>) -> R<Value> {
    let _one_at_a_time = PEOPLE.lock().unwrap_or_else(|e| e.into_inner());
    let mut a = app.db.account(id)?.ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such account".into()))?;
    if let Some(name) = &b.name {
        a.name = named(name)?;
        taken(&app, &a.name, id)?;
    }
    let mut out = false;
    if let Some(password) = &b.password {
        a.password = hashed(password)?;
        out = true;
    }
    if let Some(enabled) = b.enabled {
        out |= a.enabled && !enabled;
        a.enabled = enabled;
    }
    if let Some(adds) = b.adds {
        a.adds = adds;
    }
    if let Some(compact) = b.compact_away {
        a.compact_away = compact;
    }
    if let Some(manages) = b.manages {
        a.manages = manages;
    }
    if b.manages == Some(true) || b.password.is_some() {
        has_what_running_it_needs(&app, a.manages, &a.password)?;
    }
    someone_runs_it(&app, Some(&a), None)?;
    a_password_is_left(&app, Some(&a), None)?;
    app.db.save_account(&a)?;
    if out {
        app.db.remove_devices(None, Some(id))?;
        let mine = session_cookie(&headers).filter(|_| a.enabled);
        sign_out_everywhere(&app, id, mine.as_deref());
    }
    app.reload_players();
    Ok(Json(json!({"ok": true})))
}

/// Remove an account, with what it watched and played.
pub(super) async fn account_remove(State(app): State<App>, Path(id): Path<i64>) -> R<Value> {
    let _one_at_a_time = PEOPLE.lock().unwrap_or_else(|e| e.into_inner());
    someone_runs_it(&app, None, Some(id))?;
    a_password_is_left(&app, None, Some(id))?;
    app.db.remove_account(id)?;
    sign_out_everywhere(&app, id, None);
    app.reload_players();
    Ok(Json(json!({"ok": true})))
}

/// Sign one of an account's players out, or all of them with `all`.
pub(super) async fn device_remove(State(app): State<App>, Path((id, device)): Path<(i64, String)>) -> R<Value> {
    if device == "all" {
        app.db.remove_devices(None, Some(id))?;
    } else {
        let token = app.db.devices()?.into_iter().find(|d| d.account_id == id && device_name(&d.token) == device).map(|d| d.token).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such player".into()))?;
        app.db.remove_devices(Some(&token), None)?;
    }
    app.reload_players();
    Ok(Json(json!({"ok": true})))
}

/// What one account has played, newest first.
pub(super) async fn account_plays(State(app): State<App>, Path(id): Path<i64>) -> R<Vec<Play>> {
    Ok(Json(app.db.plays(Some(id), 200)?))
}

/// Sittings and watched marks from Plex, for the account they are to be kept under.
pub(super) async fn account_from_plex(State(app): State<App>, Path(id): Path<i64>) -> R<Value> {
    app.db.account(id)?.ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such account".into()))?;
    Ok(Json(app.plex_watched(id).await?))
}

/// What has been asked for, by anyone, with how each stands.
pub(super) async fn asks(State(app): State<App>) -> R<Vec<Value>> {
    Ok(Json(app.asks_report(None)?))
}

/// Answer an ask: `add` it to the library, or `decline` it.
pub(super) async fn ask_answer(State(app): State<App>, Path((id, answer)): Path<(i64, String)>) -> R<Value> {
    match answer.as_str() {
        "add" => Ok(Json(json!({"title_id": app.ask_add(id).await?.id}))),
        "decline" => {
            app.ask_decline(id)?;
            Ok(Json(json!({"ok": true})))
        }
        _ => Err(ApiError(StatusCode::NOT_FOUND, format!("an ask is answered with add or decline, not {answer}"))),
    }
}

/// Clear an ask away. The title it became, if any, stays in the library.
pub(super) async fn ask_remove(State(app): State<App>, Path(id): Path<i64>) -> R<Value> {
    app.db.remove_ask(id, None)?;
    app.emit(Event::Attention);
    Ok(Json(json!({"ok": true})))
}
