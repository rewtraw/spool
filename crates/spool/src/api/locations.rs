//! The places the library lives.

use super::*;

/// Every place the library lives, with whether it can be reached and how much is on it.
pub(super) async fn locations(State(app): State<App>) -> Json<Value> {
    Json(json!(app.location_report()))
}

/// Each linked Spool: what it serves, what it allows, and how it was last found.
pub(super) async fn links(State(app): State<App>) -> Json<Value> {
    Json(json!(app.link_report()))
}

/// The Spools heard of on the network that this one is not linked to. Each is an address
/// to try and no more: nothing is linked without its code or its key.
pub(super) async fn links_found(State(app): State<App>) -> Json<Value> {
    Json(json!(app.spools_found()))
}

/// Look again, now, for a linked machine's folders among those on this one.
pub(super) async fn link_find(State(app): State<App>, Path(id): Path<u32>) -> R<Value> {
    let link = app.remotes().into_iter().find(|r| r.conf.id == id).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such link".into()))?;
    app.settle_folders(&link, true).await;
    Ok(Json(json!(app.link_report())))
}

/// End a link: the machine is told, so that it can be linked again, and Spool forgets it. One
/// that cannot be told is forgotten all the same.
pub(super) async fn link_remove(State(app): State<App>, Path(id): Path<u32>) -> R<Value> {
    let link = app.remotes().into_iter().find(|r| r.conf.id == id).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such link".into()))?;
    // What it was fetching is still going there, and here would be taken for lost.
    // One that has gone for good has nothing under way that could be waited for.
    let running = if !link.seen().reachable { 0 } else { link.jobs().iter().filter(|j| !j.state.is_terminal()).count() };
    if running > 0 {
        return Err(ApiError(StatusCode::CONFLICT, format!("{} has {running} {} under way. Let them finish or cancel them first", link.conf.name, if running == 1 { "download" } else { "downloads" })));
    }
    let told = link.forget().await;
    app.settings.update(|g| {
        g.links.retain(|l| l.id != id);
        Ok(())
    })?;
    app.sync_remotes();
    app.emit(Event::Locations);
    Ok(Json(json!({"told": told})))
}

/// Link with another Spool by the code it gave. The two agree a key between themselves and
/// Spool keeps the link at once: the key is never handed to the browser to save.
pub(super) async fn link_pair(State(app): State<App>, Json(b): Json<Value>) -> R<Value> {
    let (url, code) = (b["url"].as_str().unwrap_or_default().trim().trim_end_matches('/').to_string(), b["code"].as_str().unwrap_or_default());
    let name = b["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).map(String::from).or_else(|| reqwest::Url::parse(&url).ok().and_then(|u| u.host_str().map(String::from))).unwrap_or_default();
    let key = crate::remote::pair(&url, code).await.map_err(|why| ApiError(StatusCode::BAD_REQUEST, why))?;
    let (_, id) = app
        .settings
        .update(|g| {
            let old = g.links.clone();
            let mut list = old.clone();
            match list.iter_mut().find(|l| l.url.trim_end_matches('/') == url) {
                Some(l) => l.key = key.clone(),
                None => list.push(crate::settings::LinkConf { name: name.clone(), url: url.clone(), key: key.clone(), ..Default::default() }),
            }
            (g.links, g.link_seq) = crate::remote::tidy_links(list, &old, g.link_seq).map_err(|e| anyhow::anyhow!(e))?;
            Ok(g.links.iter().find(|l| l.url.trim_end_matches('/') == url).map(|l| l.id).unwrap_or(0))
        })
        .map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
    app.sync_remotes();
    app.emit(Event::Locations);
    Ok(Json(json!({"id": id, "name": name})))
}

/// Start looking through a location for films and shows to bring in. Nothing is changed.
pub(super) async fn location_look(State(app): State<App>, Path(id): Path<u32>) -> R<Value> {
    if !app.placement().0.iter().any(|p| p.0.id == id && p.1) {
        return Err(ApiError(StatusCode::CONFLICT, "that location cannot be reached right now".into()));
    }
    if app.adoption.lock().as_ref().is_some_and(|a| a.running) {
        return Err(ApiError(StatusCode::CONFLICT, "a location is already being looked through".into()));
    }
    app.look_through(id);
    Ok(Json(json!({"started": true})))
}

/// Try a location out: can its folders be listed, read and, where Spool is meant to, written.
pub(super) async fn location_check(State(app): State<App>, Path(id): Path<u32>) -> R<Value> {
    let place = app.locations().into_iter().find(|l| l.id == id).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such location".into()))?;
    let lines = app.check_up(&place).await;
    Ok(Json(json!({"location": place.name, "ok": lines.iter().all(|l| l.ok), "checks": lines})))
}

/// Take a location's folders for the library as they are, on someone's word.
pub(super) async fn location_trust(State(app): State<App>, Path(id): Path<u32>) -> R<Value> {
    let place = app.locations().into_iter().find(|l| l.id == id).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such location".into()))?;
    let again = app.clone();
    let done = tokio::task::spawn_blocking(move || again.trust_location(&place)).await.map_err(anyhow::Error::from)?;
    done.map_err(|why| ApiError(StatusCode::CONFLICT, why))?;
    app.health_changed();
    Ok(Json(json!({"ok": true})))
}

/// What the last look found, or how far it has got.
pub(super) async fn location_found(State(app): State<App>, Path(id): Path<u32>) -> Json<Value> {
    Json(json!(app.adoption_of(id)))
}

#[derive(Deserialize)]
pub(super) struct LocationAdd {
    #[serde(default)]
    picks: Vec<crate::adopt::Pick>,
    #[serde(default)]
    monitor: bool,
}

/// Add what the last look was sure of, and whichever unclear ones the caller has settled.
pub(super) async fn location_add(State(app): State<App>, Path(id): Path<u32>, Json(b): Json<LocationAdd>) -> R<Value> {
    if app.adoption.lock().as_ref().is_some_and(|a| a.running) {
        return Err(ApiError(StatusCode::CONFLICT, "a location is already being worked on".into()));
    }
    // What was found here may have been kept from before another location was looked through.
    match app.adoption_of(id) {
        Some(kept) => *app.adoption.lock() = Some(kept),
        None => return Err(ApiError(StatusCode::CONFLICT, "look through the location first".into())),
    }
    if let Some(a) = app.adoption.lock().as_mut() {
        (a.running, a.done, a.total) = (true, 0, 0);
        a.step = "adding".into();
    }
    tokio::spawn(async move {
        if let Err(e) = app.adopt_add(id, b.picks, b.monitor).await {
            tracing::warn!(error = %e, "could not add titles from the location");
            app.adoption_failed(&format!("{e:#}"));
        }
    });
    Ok(Json(json!({"started": true})))
}
