use crate::models::{Episode, Genre, LocalState, MediaItem, Season};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use web_sys::{UrlSearchParams, window};

const STATE_KEY: &str = "reel-rust-state";
const SESSION_KEY: &str = "reel-rust-session";
const GUEST_BACKUP_KEY: &str = "reel-rust-guest-backup";

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub supabase_url: String,
    pub supabase_anon_key: String,
    pub host_url: String,
    pub auth_configured: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthSession {
    pub access_token: String,
    pub refresh_token: String,
    pub user_id: String,
    pub email: String,
    pub provider: String,
}

fn storage() -> Option<web_sys::Storage> {
    window()?.local_storage().ok().flatten()
}

fn origin() -> String {
    window().and_then(|w| w.location().origin().ok())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "http://localhost:8080".into())
}

pub fn load_local_state() -> LocalState {
    let Some(storage) = storage() else { return LocalState::default(); };
    let mut state = storage.get_item(STATE_KEY).ok().flatten()
        .and_then(|raw| serde_json::from_str::<LocalState>(&raw).ok());

    if state.is_none() {
        let legacy_profiles = storage.get_item("mw-profiles").ok().flatten()
            .and_then(|raw| serde_json::from_str::<Vec<crate::models::Profile>>(&raw).ok());
        let legacy_settings = storage.get_item("mw-settings").ok().flatten()
            .and_then(|raw| serde_json::from_str::<crate::models::Preferences>(&raw).ok());
        let active_id = storage.get_item("mw-active-profile").ok().flatten()
            .unwrap_or_else(|| "guest".into());
        let mut imported = LocalState {
            profiles: legacy_profiles.unwrap_or_default(),
            active_profile_id: active_id,
            settings: legacy_settings.unwrap_or_default(),
        };
        if imported.profiles.is_empty() {
            let mut guest = crate::models::Profile::default();
            if let Some(raw) = storage.get_item("mw-lib").ok().flatten() {
                if let Ok(lib) = serde_json::from_str(&raw) { guest.lib = lib; }
            }
            imported.profiles.push(guest);
            imported.active_profile_id = "guest".into();
        }
        state = Some(imported);
    }

    let mut state = state.unwrap_or_default();
    state.normalize();
    state
}

pub fn save_local_state(state: &LocalState) {
    let Some(storage) = storage() else { return; };
    if let Ok(raw) = serde_json::to_string(state) {
        let _ = storage.set_item(STATE_KEY, &raw);
        let _ = storage.set_item("mw-profiles", &serde_json::to_string(&state.profiles).unwrap_or_default());
        let _ = storage.set_item("mw-active-profile", &state.active_profile_id);
        let _ = storage.set_item("mw-settings", &serde_json::to_string(&state.settings).unwrap_or_default());
        let _ = storage.set_item("mw-lib", &serde_json::to_string(&state.active_profile().lib).unwrap_or_default());
    }
}


pub fn save_guest_backup(state: &LocalState) {
    let Some(storage) = storage() else { return; };
    if let Ok(raw) = serde_json::to_string(state) {
        let _ = storage.set_item(GUEST_BACKUP_KEY, &raw);
    }
}

pub fn restore_guest_backup() -> LocalState {
    let mut state = storage()
        .and_then(|storage| storage.get_item(GUEST_BACKUP_KEY).ok().flatten())
        .and_then(|raw| serde_json::from_str::<LocalState>(&raw).ok())
        .unwrap_or_default();
    state.normalize();
    state
}

pub fn clear_guest_backup() {
    if let Some(storage) = storage() {
        let _ = storage.remove_item(GUEST_BACKUP_KEY);
    }
}

pub fn load_session() -> Option<AuthSession> {
    storage()?.get_item(SESSION_KEY).ok().flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
}

fn save_session(session: &AuthSession) {
    if let (Some(storage), Ok(raw)) = (storage(), serde_json::to_string(session)) {
        let _ = storage.set_item(SESSION_KEY, &raw);
    }
}

pub async fn sign_out(config: &AppConfig, session: &AuthSession) -> Result<(), String> {
    let url = format!("{}/auth/v1/logout", config.supabase_url.trim_end_matches('/'));
    let response = Client::new().post(url)
        .header("apikey", &config.supabase_anon_key)
        .bearer_auth(&session.access_token)
        .send().await.map_err(|error| error.to_string())?;
    if response.status().is_success() { Ok(()) }
    else { Err(format!("Supabase sign-out failed ({})", response.status())) }
}

pub fn clear_session() {
    if let Some(storage) = storage() {
        let _ = storage.remove_item(SESSION_KEY);
    }
}

pub fn oauth_callback_session() -> Option<AuthSession> {
    let hash = window()?.location().hash().ok()?;
    let params = UrlSearchParams::new_with_str(hash.trim_start_matches('#')).ok()?;
    let access_token = params.get("access_token")?;
    if access_token.is_empty() { return None; }
    let refresh_token = params.get("refresh_token").unwrap_or_default();
    let provider = params.get("provider").unwrap_or_else(|| "oauth".into());
    Some(AuthSession {
        access_token,
        refresh_token,
        user_id: String::new(),
        email: String::new(),
        provider,
    })
}

pub fn begin_oauth(config: &AppConfig, provider: &str) -> Result<(), String> {
    if !config.auth_configured { return Err("Sign-in is not configured on this deployment.".into()); }
    let redirect = js_sys::encode_uri_component(&origin()).as_string().unwrap_or_default();
    let url = format!(
        "{}/auth/v1/authorize?provider={}&redirect_to={}&flow_type=implicit",
        config.supabase_url.trim_end_matches('/'),
        provider,
        redirect
    );
    window().ok_or("Browser window is unavailable")?
        .location().set_href(&url).map_err(|_| "Could not open the sign-in provider".to_string())
}

pub async fn finish_auth(mut session: AuthSession, config: &AppConfig) -> Result<AuthSession, String> {
    let url = format!("{}/auth/v1/user", config.supabase_url.trim_end_matches('/'));
    let response = Client::new().get(url)
        .header("apikey", &config.supabase_anon_key)
        .bearer_auth(&session.access_token)
        .send().await.map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("Supabase rejected the session ({})", response.status()));
    }
    let user: Value = response.json().await.map_err(|error| error.to_string())?;
    session.user_id = user.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    session.email = user.get("email").and_then(Value::as_str).unwrap_or_default().to_string();
    if let Some(provider) = user.pointer("/app_metadata/provider").and_then(Value::as_str) {
        session.provider = provider.to_string();
    }
    if session.user_id.is_empty() { return Err("Supabase returned a session without a user id.".into()); }
    save_session(&session);
    if let Some(w) = window() {
        if let Ok(history) = w.history() {
            let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&origin()));
        }
    }
    Ok(session)
}

pub async fn load_cloud_state(config: &AppConfig, session: &AuthSession) -> Result<Option<Value>, String> {
    let url = format!("{}/rest/v1/reel_account_state", config.supabase_url.trim_end_matches('/'));
    let response = Client::new().get(url)
        .query(&[("select", "state"), ("user_id", format!("eq.{}", session.user_id).as_str())])
        .header("apikey", &config.supabase_anon_key)
        .bearer_auth(&session.access_token)
        .send().await.map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("Cloud restore failed ({})", response.status()));
    }
    let rows: Vec<Value> = response.json().await.map_err(|error| error.to_string())?;
    Ok(rows.first().and_then(|row| row.get("state")).cloned())
}

pub async fn save_cloud_state(config: &AppConfig, session: &AuthSession, state: &LocalState) -> Result<(), String> {
    if session.user_id.is_empty() { return Err("The signed-in user id is missing.".into()); }
    let url = format!("{}/rest/v1/reel_account_state?on_conflict=user_id", config.supabase_url.trim_end_matches('/'));
    let payload = json!({
        "user_id": session.user_id,
        "account": { "email": session.email, "provider": session.provider },
        "state": state,
        "updated_at": js_sys::Date::new_0().to_iso_string().as_string().unwrap_or_default()
    });
    let response = Client::new().post(url)
        .header("apikey", &config.supabase_anon_key)
        .bearer_auth(&session.access_token)
        .header("Prefer", "resolution=merge-duplicates,return=minimal")
        .json(&payload)
        .send().await.map_err(|error| error.to_string())?;
    if response.status().is_success() { Ok(()) }
    else { Err(format!("Cloud save failed ({})", response.status())) }
}

pub async fn load_config() -> AppConfig {
    let url = format!("{}/api/config", origin());
    let Ok(response) = Client::new().get(url).send().await else {
        return AppConfig::default();
    };
    if !response.status().is_success() {
        return AppConfig::default();
    }
    response.json::<AppConfig>().await.unwrap_or_default()
}


pub fn shared_route() -> Option<(String, i64)> {
    let search = window()?.location().search().ok()?;
    let params = UrlSearchParams::new_with_str(&search).ok()?;
    let value = params.get("reel_route")?;
    let (kind, id) = value.split_once('/')?;
    if !matches!(kind, "movie" | "tv") { return None; }
    let id = id.parse::<i64>().ok()?;
    if id <= 0 { return None; }
    Some((kind.to_string(), id))
}

pub async fn tmdb(path: &str, params: &[(String, String)]) -> Result<Value, String> {
    let url = format!("{}/api/tmdb", origin());
    let mut query = vec![("path".to_string(), path.to_string())];
    query.extend_from_slice(params);
    let response = Client::new().get(url).query(&query).send().await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(if body.is_empty() { format!("TMDB returned {status}") } else { body });
    }
    response.json().await.map_err(|error| error.to_string())
}

pub async fn load_genres(media_type: &str) -> Result<Vec<Genre>, String> {
    let value = tmdb(&format!("/genre/{media_type}/list"), &[]).await?;
    serde_json::from_value(value.get("genres").cloned().unwrap_or_else(|| json!([])))
        .map_err(|error| error.to_string())
}

pub async fn load_discovery(
    media_type: &str,
    query: &str,
    sort: &str,
    genre: &str,
    year_from: &str,
    year_to: &str,
    min_rating: f64,
    favorites: &[i64],
) -> Result<Vec<MediaItem>, String> {
    let kind = if media_type == "tv" { "tv" } else { "movie" };
    let searching = !query.trim().is_empty();
    let endpoint = if searching { format!("/search/{kind}") } else { format!("/discover/{kind}") };
    let pages = if searching { 3 } else { 5 };
    let date_key = if kind == "tv" { "first_air_date" } else { "primary_release_date" };
    let order = if kind == "tv" && sort.starts_with("primary_release_date") {
        sort.replace("primary_release_date", "first_air_date")
    } else { sort.to_string() };

    let requests = (1..=pages).map(|page| {
        let endpoint = endpoint.clone();
        let query = query.to_string();
        let order = order.clone();
        async move {
        let mut params = vec![("page".into(), page.to_string()), ("include_adult".into(), "false".into())];
        if searching {
            params.push(("query".into(), query.trim().into()));
        } else {
            params.push(("sort_by".into(), if sort == "personalized" { "popularity.desc".into() } else { order.clone() }));
            params.push(("vote_count.gte".into(), if sort.starts_with("vote") { "300" } else if sort.starts_with("primary") { "15" } else { "50" }.into()));
            if !genre.is_empty() { params.push(("with_genres".into(), genre.into())); }
            if !year_from.is_empty() { params.push((format!("{date_key}.gte"), format!("{year_from}-01-01"))); }
            if !year_to.is_empty() { params.push((format!("{date_key}.lte"), format!("{year_to}-12-31"))); }
            if min_rating > 0.0 { params.push(("vote_average.gte".into(), min_rating.to_string())); }
        }
        tmdb(&endpoint, &params).await
        }
    });
    let responses = futures::future::join_all(requests).await;
    let mut successful = 0usize;
    let mut seen = HashSet::new();
    let mut all = Vec::new();
    for response in responses {
        if let Ok(value) = response {
            successful += 1;
            if let Some(rows) = value.get("results").and_then(Value::as_array) {
                for row in rows {
                    if let Ok(mut item) = serde_json::from_value::<MediaItem>(row.clone()) {
                        if item.id > 0 && !item.poster_path.is_empty() && seen.insert(item.id) {
                            item.media_type = kind.into();
                            if searching {
                                let year = item.year().parse::<i32>().unwrap_or_default();
                                if !genre.is_empty() && !item.genre_ids.iter().any(|id| id.to_string() == genre) { continue; }
                                if !year_from.is_empty() && year < year_from.parse().unwrap_or_default() { continue; }
                                if !year_to.is_empty() && year > year_to.parse().unwrap_or(i32::MAX) { continue; }
                                if item.vote_average < min_rating { continue; }
                            }
                            all.push(item);
                        }
                    }
                }
            }
        }
    }
    if successful == 0 { return Err("TMDB could not be reached. Check the server's TMDB_API_KEY and network.".into()); }
    if sort == "personalized" && !favorites.is_empty() {
        all.sort_by(|a, b| {
            let score = |item: &MediaItem| item.genre_ids.iter().filter(|id| favorites.contains(id)).count();
            score(b).cmp(&score(a)).then_with(|| b.popularity.total_cmp(&a.popularity))
        });
    } else if sort.starts_with("vote") {
        all.sort_by(|a, b| b.vote_average.total_cmp(&a.vote_average));
    } else if sort.starts_with("primary") {
        all.sort_by(|a, b| b.year().cmp(a.year()));
    }
    Ok(all)
}

pub async fn load_details(item: &MediaItem) -> Result<Value, String> {
    tmdb(&format!("/{}/{}", item.kind(), item.id), &[("append_to_response".into(), "credits,videos".into())]).await
}

pub async fn load_season(id: i64, season: u32) -> Result<Vec<Episode>, String> {
    let value = tmdb(&format!("/tv/{id}/season/{season}"), &[]).await?;
    serde_json::from_value(value.get("episodes").cloned().unwrap_or_else(|| json!([])))
        .map_err(|error| error.to_string())
}

pub fn parse_seasons(details: &Value) -> Vec<Season> {
    serde_json::from_value(details.get("seasons").cloned().unwrap_or_else(|| json!([])))
        .unwrap_or_default()
}