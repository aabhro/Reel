use crate::{
    api::{
        begin_oauth, clear_session, finish_auth, load_cloud_state, load_config, load_details,
        load_discovery, load_genres, load_local_state, load_season, load_session,
        oauth_callback_session, restore_guest_backup, save_cloud_state, save_guest_backup,
        save_local_state, clear_guest_backup, shared_route, sign_out,
        AppConfig, AuthSession,
    },
    models::{CastMember, Episode, Genre, Library, LocalState, MediaItem, Profile, Season},
};
use dioxus::prelude::*;
use keyboard_types::Key;
use serde_json::{json, Value};
use wasm_bindgen::{closure::Closure, JsCast};
use web_sys::{window, MessageEvent};

const SORTS: [(&str, &str); 6] = [
    ("popularity.desc", "Popular"),
    ("vote_average.desc", "Top rated"),
    ("primary_release_date.desc", "Newest"),
    ("revenue.desc", "Box office"),
    ("original_title.asc", "A–Z"),
    ("personalized", "For you"),
];

fn timestamp() -> u64 {
    js_sys::Date::now().max(0.0) as u64
}

fn persist(
    mut state: Signal<LocalState>,
    config: Signal<AppConfig>,
    session: Signal<Option<AuthSession>>,
) {
    state.with_mut(LocalState::normalize);
    let snapshot = state.read().clone();
    save_local_state(&snapshot);
    let config = config.read().clone();
    let session = session.read().clone();
    if let Some(session) = session {
        if config.auth_configured {
            spawn(async move {
                if let Err(error) = save_cloud_state(&config, &session, &snapshot).await {
                    web_sys::console::warn_1(&format!("Reel cloud sync: {error}").into());
                }
            });
        }
    }
}

fn queue_discovery(
    mut results: Signal<Vec<MediaItem>>,
    mut loading: Signal<bool>,
    mut status: Signal<String>,
    media_type: String,
    query: String,
    sort: String,
    genre: String,
    year_from: String,
    year_to: String,
    rating: f64,
    favorites: Vec<i64>,
) {
    loading.set(true);
    status.set("Loading titles…".into());
    spawn(async move {
        match load_discovery(
            &media_type, &query, &sort, &genre, &year_from, &year_to, rating, &favorites,
        ).await {
            Ok(items) => {
                status.set(if items.is_empty() { "No titles match these filters.".into() } else { String::new() });
                results.set(items);
            }
            Err(error) => {
                status.set(format!("Could not reach TMDB. {error}"));
                results.set(Vec::new());
            }
        }
        loading.set(false);
    });
}

fn active_profile(state: &LocalState) -> Profile {
    state.active_profile()
}

fn poster_url(item: &MediaItem, size: &str) -> String {
    item.poster_url(size)
}

fn episode_progress(item: &MediaItem, state: &LocalState) -> Option<MediaItem> {
    state.active_profile().lib.prog.get(&item.progress_key()).cloned()
}

fn add_to_history(state: &mut LocalState, item: &MediaItem) {
    let profile_id = state.active_profile_id.clone();
    if let Some(profile) = state.profiles.iter_mut().find(|profile| profile.id == profile_id) {
        let mut entry = item.clone();
        entry.at = timestamp();
        profile.lib.hist.retain(|old| old.library_key() != item.library_key());
        profile.lib.hist.insert(0, entry);
        profile.lib.hist.truncate(100);
    }
}

fn set_progress(state: &mut LocalState, item: &MediaItem, time: f64, duration: f64, done: bool) {
    if duration <= 0.0 { return; }
    let profile_id = state.active_profile_id.clone();
    if let Some(profile) = state.profiles.iter_mut().find(|profile| profile.id == profile_id) {
        let mut progress = item.clone();
        progress.t = time.max(0.0);
        progress.d = duration.max(0.0);
        progress.at = timestamp();
        progress.done = done || (duration > 0.0 && time / duration > 0.92);
        profile.lib.prog.insert(progress.progress_key(), progress);
    }
}

fn share_url(item: &MediaItem) -> String {
    let base = window().and_then(|w| w.location().origin().ok())
        .unwrap_or_else(|| "http://localhost:8080".into());
    format!("{base}/{}/{}/", item.kind(), item.id)
}

fn begin_playback(
    item: &MediaItem,
    mut state: Signal<LocalState>,
    mut player: Signal<Option<MediaItem>>,
    config: Signal<AppConfig>,
    session: Signal<Option<AuthSession>>,
) {
    let mut selected = item.clone();
    if selected.kind() == "tv" {
        selected.season_number = selected.season_number.max(1);
        selected.episode_number = selected.episode_number.max(1);
    }
    let progress = episode_progress(&selected, &state.read().clone());
    if let Some(progress) = progress {
        selected.t = progress.t;
        selected.d = progress.d;
        selected.at = progress.at;
        selected.done = progress.done;
    }
    state.with_mut(|current| add_to_history(current, &selected));
    persist(state, config, session);
    player.set(Some(selected));
}

fn movie_details(value: &Value) -> String {
    value.get("genres").and_then(Value::as_array)
        .map(|genres| genres.iter().filter_map(|g| g.get("name").and_then(Value::as_str))
            .collect::<Vec<_>>().join(" · "))
        .unwrap_or_default()
}

fn display_runtime(value: &Value) -> String {
    let runtime = value.get("runtime").and_then(Value::as_u64)
        .or_else(|| value.pointer("/episode_run_time/0").and_then(Value::as_u64));
    runtime.map(|minutes| format!("{}h {}m", minutes / 60, minutes % 60)).unwrap_or_default()
}

fn start_oauth(
    provider: &'static str,
    config: Signal<AppConfig>,
    state: Signal<LocalState>,
    mut status: Signal<String>,
) {
    save_guest_backup(&state.read().clone());
    let config = config.read().clone();
    if let Err(error) = begin_oauth(&config, provider) { status.set(error); }
}

fn handle_player_message(
    player: Signal<Option<MediaItem>>,
    state: Signal<LocalState>,
    config: Signal<AppConfig>,
    session: Signal<Option<AuthSession>>,
) {
    let mut player = player;
    let mut state = state;
    let config = config;
    let session = session;
    let handler = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
        if event.origin() != "https://cinesrc.st" { return; }
        let data = event.data();
        let kind = js_sys::Reflect::get(&data, &"type".into()).ok()
            .and_then(|value| value.as_string()).unwrap_or_default();
        let mut current = match player.read().clone() { Some(item) => item, None => return };
        match kind.as_str() {
            "cinesrc:timeupdate" => {
                current.t = js_sys::Reflect::get(&data, &"currentTime".into()).ok().and_then(|v| v.as_f64()).unwrap_or(current.t);
                current.d = js_sys::Reflect::get(&data, &"duration".into()).ok().and_then(|v| v.as_f64()).unwrap_or(current.d);
                if current.d > 0.0 {
                    let done = current.t / current.d > 0.92;
                    state.with_mut(|store| set_progress(store, &current, current.t, current.d, done));
                    persist(state, config, session);
                }
                player.set(Some(current));
            }
            "cinesrc:pause" | "cinesrc:ended" => {
                if kind == "cinesrc:ended" { current.t = current.d.max(current.t); current.done = true; }
                state.with_mut(|store| set_progress(store, &current, current.t, current.d, current.done));
                persist(state, config, session);
                player.set(Some(current));
            }
            "cinesrc:nextepisode" => {
                let season = js_sys::Reflect::get(&data, &"season".into()).ok().and_then(|v| v.as_f64()).unwrap_or(current.season_number as f64);
                let episode = js_sys::Reflect::get(&data, &"episode".into()).ok().and_then(|v| v.as_f64()).unwrap_or((current.episode_number + 1) as f64);
                current.season_number = season as u32;
                current.episode_number = episode as u32;
                current.t = 0.0;
                current.d = 0.0;
                current.done = false;
                player.set(Some(current));
            }
            "cinesrc:close" => {
                player.set(None);
            }
            _ => {}
        }
    });
    if let Some(w) = window() {
        let _ = w.add_event_listener_with_callback("message", handler.as_ref().unchecked_ref());
    }
    handler.forget();
}

#[component]
pub fn App() -> Element {
    let mut state = use_signal(load_local_state);
    let config = use_signal(AppConfig::default);
    let mut session = use_signal(load_session);
    let mut query = use_signal(String::new);
    let mut media_type = use_signal(|| state.read().settings.media_type.clone());
    let mut view = use_signal(|| state.read().settings.default_view.clone());
    let mut sort = use_signal(|| state.read().settings.sort.clone());
    let mut genre = use_signal(String::new);
    let mut year_from = use_signal(String::new);
    let mut year_to = use_signal(String::new);
    let mut rating = use_signal(|| 0.0_f64);
    let results = use_signal(Vec::<MediaItem>::new);
    let mut genres = use_signal(Vec::<Genre>::new);
    let loading = use_signal(|| false);
    let mut status = use_signal(String::new);
    let mut selected = use_signal(|| None::<MediaItem>);
    let mut details = use_signal(|| None::<Value>);
    let mut seasons = use_signal(Vec::<Season>::new);
    let mut episodes = use_signal(Vec::<Episode>::new);
    let mut chosen_season = use_signal(|| 1_u32);
    let mut chosen_episode = use_signal(|| 1_u32);
    let mut player = use_signal(|| None::<MediaItem>);
    let mut overlay = use_signal(String::new);
    let mut library_tab = use_signal(|| "list".to_string());
    let mut profile_name_edit = use_signal(String::new);
    let mut auth_status = use_signal(String::new);
    let mut booted = use_signal(|| false);

    use_effect(move || {
        if booted() { return; }
        booted.set(true);
        let mut config_signal = config;
        let mut state_signal = state;
        let mut session_signal = session;
        let mut results_signal = results;
        let mut genres_signal = genres;
        let mut loading_signal = loading;
        let mut status_signal = status;
        let mut selected_signal = selected;
        let mut details_signal = details;
        let mut media_signal = media_type;
        let mut sort_signal = sort;
        let mut view_signal = view;
        let shared = shared_route();
        let initial_type = media_type();
        let initial_sort = sort();
        let initial_view = view();
        spawn(async move {
            let public_config = load_config().await;
            config_signal.set(public_config.clone());

            if let Some(callback) = oauth_callback_session() {
                match finish_auth(callback, &public_config).await {
                    Ok(auth) => { session_signal.set(Some(auth)); }
                    Err(error) => auth_status.set(error),
                }
            }

            if let Some(auth) = session_signal.read().clone() {
                if public_config.auth_configured {
                    match load_cloud_state(&public_config, &auth).await {
                        Ok(Some(remote)) => {
                            if let Ok(mut restored) = serde_json::from_value::<LocalState>(remote) {
                                restored.normalize();
                                state_signal.set(restored.clone());
                                save_local_state(&restored);
                            }
                        }
                        Ok(None) => {
                            let local = state_signal.read().clone();
                            let _ = save_cloud_state(&public_config, &auth, &local).await;
                        }
                        Err(error) => auth_status.set(format!("Cloud sync: {error}")),
                    }
                }
            }

            let current = state_signal.read().clone();
            let profile = current.active_profile();
            let prefs = current.settings.clone();
            let media = if prefs.media_type == "tv" { "tv" } else { initial_type.as_str() };
            media_signal.set(media.to_string());
            sort_signal.set(prefs.sort.clone());
            view_signal.set(prefs.default_view.clone());
            if let Ok(found_genres) = load_genres(media).await { genres_signal.set(found_genres); }
            loading_signal.set(true);
            match load_discovery(
                media, "", &initial_sort, "", "", "", 0.0, &profile.favorites,
            ).await {
                Ok(items) => { results_signal.set(items); status_signal.set(String::new()); }
                Err(error) => { status_signal.set(error); }
            }
            loading_signal.set(false);
            if let Some((kind, id)) = shared {
                let mut item = MediaItem { id, media_type: kind, ..MediaItem::default() };
                if let Ok(value) = load_details(&item).await {
                    if let Ok(full) = serde_json::from_value::<MediaItem>(value.clone()) {
                        item = full;
                        if item.media_type.is_empty() {
                            item.media_type = if value.get("first_air_date").is_some() { "tv".into() } else { "movie".into() };
                        }
                    }
                    selected_signal.set(Some(item));
                    details_signal.set(Some(value));
                }
            }
            let _ = initial_view;
        });
    });

    use_effect(move || {
        handle_player_message(player, state, config, session);
    });

    let active = active_profile(&state.read().clone());
    let prefs = state.read().settings.clone();
    let poster_size = prefs.poster_size;
    let base_class = if prefs.theme == "light" { "reel-app light" } else { "reel-app dark" };
    let root_style = format!("--accent:{};--poster-scale:{};", prefs.accent, poster_size);
    let results_snapshot = results.read().clone();
    let genres_snapshot = genres.read().clone();
    let selected_item = selected.read().clone();
    let detail_value = details.read().clone().unwrap_or(Value::Null);
    let cast: Vec<CastMember> = serde_json::from_value(
        detail_value.pointer("/credits/cast").cloned().unwrap_or_else(|| json!([]))
    ).unwrap_or_default();
    let details_seasons = crate::api::parse_seasons(&detail_value);
    let title_year = selected_item.as_ref().map(|item| {
        let year = item.year();
        if year.is_empty() { item.display_title().to_string() }
        else { format!("{} ({year})", item.display_title()) }
    }).unwrap_or_default();
    let player_item = player.read().clone();
    let player_src = player_item.as_ref().map(|item| {
        let resume = if item.t > 30.0 && !item.done { format!("&t={}", item.t.floor() as u64) } else { String::new() };
        let accent = prefs.accent.trim_start_matches('#');
        if item.kind() == "tv" {
            format!("https://cinesrc.st/embed/tv/{}?s={}&e={}&color=%23{}&back=close{}", item.id, item.season_number.max(1), item.episode_number.max(1), accent, resume)
        } else {
            format!("https://cinesrc.st/embed/movie/{}?color=%23{}&back=close{}", item.id, accent, resume)
        }
    }).unwrap_or_default();
    let list_count = active.lib.list.len();
    let history_count = active.lib.hist.len();
    let progress_values: Vec<MediaItem> = {
        let mut values = active.lib.prog.values().cloned().collect::<Vec<_>>();
        values.sort_by(|a, b| b.at.cmp(&a.at));
        values
    };
    let completed_count = progress_values.iter().filter(|item| item.done).count();
    let watched_seconds: f64 = progress_values.iter().map(|item| if item.done { item.d } else { item.t }).sum();
    let minutes_watched = (watched_seconds / 60.0).round() as u64;
    let detail_genres = movie_details(&detail_value);
    let runtime = display_runtime(&detail_value);
    let tagline = detail_value.get("tagline").and_then(Value::as_str).unwrap_or_default().to_string();
    let overview = detail_value.get("overview").and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .or_else(|| selected_item.as_ref().map(|item| item.overview.as_str()))
        .unwrap_or("No description available.").to_string();
    let director = detail_value.pointer("/credits/crew").and_then(Value::as_array)
        .map(|crew| crew.iter().filter(|person| person.get("job").and_then(Value::as_str) == Some("Director"))
            .filter_map(|person| person.get("name").and_then(Value::as_str)).collect::<Vec<_>>().join(", "))
        .unwrap_or_default();
    let trailer = detail_value.pointer("/videos/results").and_then(Value::as_array)
        .and_then(|videos| videos.iter().find(|video| video.get("site").and_then(Value::as_str) == Some("YouTube")
            && video.get("type").and_then(Value::as_str) == Some("Trailer")))
        .and_then(|video| video.get("key").and_then(Value::as_str)).unwrap_or_default().to_string();
    let share_feedback = if title_year.is_empty() { String::new() } else { "Share this title".into() };
    let detail_play_label = selected_item.as_ref()
        .map(|item| if item.kind() == "tv" { "Play episode" } else { "Watch now" })
        .unwrap_or("Watch now");
    let auth_configured = config.read().auth_configured;
    let signed_in = session.read().clone();
    let selected_for_play = selected_item.clone();
    let selected_for_watchlist = selected_item.clone();
    let selected_for_share = selected_item.clone();

    rsx! {
        document::Title { "Reel — Discover your next favourite" }
        document::Stylesheet { href: asset!("/assets/reel.css") }
        main {
            class: "{base_class}",
            style: "{root_style}",
            div { class: "ambient ambient-one" }
            div { class: "ambient ambient-two" }
            div { class: "grain" }

            header { class: "topbar glass-panel",
                a { class: "brand", href: "/", aria_label: "Reel home",
                    span { class: "brand-symbol", "R" }
                    span { class: "brand-copy", strong { "REEL" } small { "A world of stories" } }
                }
                div { class: "search-shell",
                    span { class: "search-icon", "⌕" }
                    input {
                        r#type: "search",
                        placeholder: "Search films, shows, stories…",
                        value: "{query}",
                        oninput: move |event| query.set(event.value()),
                        onkeydown: {
                            let query = query;
                            let media_type = media_type;
                            let sort = sort;
                            let genre = genre;
                            let year_from = year_from;
                            let year_to = year_to;
                            let rating = rating;
                            let results = results;
                            let loading = loading;
                            let status = status;
                            let state = state;
                            move |event| {
                                if event.key() == Key::Enter {
                                    let profile = state.read().active_profile();
                                    queue_discovery(results, loading, status, media_type(), query(), sort(), genre(), year_from(), year_to(), rating(), profile.favorites);
                                }
                            }
                        }
                    }
                    button {
                        class: "search-submit",
                        disabled: loading(),
                        onclick: move |_| {
                            let profile = state.read().active_profile();
                            queue_discovery(results, loading, status, media_type(), query(), sort(), genre(), year_from(), year_to(), rating(), profile.favorites);
                        },
                        "Search"
                    }
                }
                nav { class: "toolbar-actions",
                    div { class: "segmented",
                        button { class: if media_type() == "movie" { "active" } else { "" }, onclick: move |_| {
                            media_type.set("movie".into()); state.with_mut(|s| s.settings.media_type = "movie".into()); persist(state, config, session); genre.set(String::new()); selected.set(None);
                            let p = state.read().active_profile();
                            sort.set(state.read().settings.sort.clone());
                            spawn(async move { if let Ok(found) = load_genres("movie").await { genres.set(found); } });
                            queue_discovery(results, loading, status, "movie".into(), query(), sort(), genre(), year_from(), year_to(), rating(), p.favorites);
                        }, "Films" }
                        button { class: if media_type() == "tv" { "active" } else { "" }, onclick: move |_| {
                            media_type.set("tv".into()); state.with_mut(|s| s.settings.media_type = "tv".into()); persist(state, config, session); genre.set(String::new()); selected.set(None);
                            let p = state.read().active_profile();
                            spawn(async move { if let Ok(found) = load_genres("tv").await { genres.set(found); } });
                            queue_discovery(results, loading, status, "tv".into(), query(), sort(), genre(), year_from(), year_to(), rating(), p.favorites);
                        }, "Series" }
                    }
                    div { class: "segmented view-switch",
                        button { class: if view() == "wall" { "active" } else { "" }, aria_label: "Poster wall view", onclick: move |_| { view.set("wall".into()); state.with_mut(|s| s.settings.default_view = "wall".into()); persist(state, config, session); }, "▦" }
                        button { class: if view() == "list" { "active" } else { "" }, aria_label: "List view", onclick: move |_| { view.set("list".into()); state.with_mut(|s| s.settings.default_view = "list".into()); persist(state, config, session); }, "☷" }
                    }
                    button { class: "icon-button", title: "Filters", onclick: move |_| overlay.set(if overlay() == "filters" { String::new() } else { "filters".into() }), "☷" }
                    button { class: "icon-button", title: "Your library", onclick: move |_| overlay.set("library".into()),
                        span { "▤" }
                        if list_count > 0 { span { class: "tiny-count", "{list_count}" } }
                    }
                    button { class: "profile-pill", onclick: move |_| overlay.set("profiles".into()),
                        span { class: "avatar-small", "{active.name.chars().next().unwrap_or('G')}" }
                        span { class: "profile-label", "{active.name}" }
                        span { class: "chevron", "⌄" }
                    }
                    button { class: "icon-button settings-button", title: "Preferences", onclick: move |_| overlay.set("settings".into()), "⚙" }
                }
            }

            if overlay() == "filters" {
                section { class: "floating-panel glass-panel filter-popover",
                    div { class: "panel-heading",
                        div { small { "REFINE YOUR DISCOVERY" } h2 { "Filters" } }
                        button { class: "close-button", onclick: move |_| overlay.set(String::new()), "×" }
                    }
                    div { class: "filter-grid",
                        label { "Sort by",
                            select { value: "{sort}", onchange: move |event| sort.set(event.value()),
                                for (value, label) in SORTS { option { value: "{value}", "{label}" } }
                            }
                        }
                        label { "Genre",
                            select { value: "{genre}", onchange: move |event| genre.set(event.value()),
                                option { value: "", "All genres" }
                                for value in genres_snapshot.iter() { option { value: "{value.id}", "{value.name}" } }
                            }
                        }
                        label { "From year",
                            input { value: "{year_from}", placeholder: "e.g. 1990", maxlength: "4", oninput: move |event| year_from.set(event.value().chars().filter(|c| c.is_ascii_digit()).take(4).collect()) }
                        }
                        label { "To year",
                            input { value: "{year_to}", placeholder: "e.g. 2026", maxlength: "4", oninput: move |event| year_to.set(event.value().chars().filter(|c| c.is_ascii_digit()).take(4).collect()) }
                        }
                        label { class: "rating-filter", "Minimum rating",
                            output { "{rating:.1} / 10" }
                            input { r#type: "range", min: "0", max: "9", step: "0.5", value: "{rating}", oninput: move |event| rating.set(event.value().parse().unwrap_or(0.0)) }
                        }
                    }
                    div { class: "panel-actions",
                        button { class: "button-subtle", onclick: move |_| {
                            genre.set(String::new()); year_from.set(String::new()); year_to.set(String::new()); rating.set(0.0); sort.set("popularity.desc".into());
                        }, "Reset" }
                        button { class: "button-primary", onclick: move |_| {
                            let selected_sort = sort();
                            state.with_mut(|s| { s.settings.sort = selected_sort.clone(); s.settings.media_type = media_type(); });
                            persist(state, config, session);
                            let profile = state.read().active_profile();
                            queue_discovery(results, loading, status, media_type(), query(), selected_sort, genre(), year_from(), year_to(), rating(), profile.favorites);
                            overlay.set(String::new());
                        }, "Apply filters" }
                    }
                }
            }

            if view() == "wall" {
                section { class: "poster-stage",
                    div { class: "stage-label",
                        span { "NOW SHOWING" }
                        span { class: "stage-divider" }
                        span { "{results_snapshot.len()} TITLES" }
                    }
                    if loading() && results_snapshot.is_empty() {
                        div { class: "empty-state glass-panel",
                            div { class: "loader-orbit" }
                            h2 { "Finding your next story" }
                            p { "Gathering films and series from across the catalogue…" }
                        }
                    } else if results_snapshot.is_empty() {
                        div { class: "empty-state glass-panel",
                            span { class: "empty-icon", "✦" }
                            h2 { "Your next favourite is out there" }
                            p { "{status}" }
                            button { class: "button-primary", onclick: move |_| {
                                let profile = state.read().active_profile();
                                queue_discovery(results, loading, status, media_type(), String::new(), sort(), String::new(), String::new(), String::new(), 0.0, profile.favorites);
                            }, "Explore popular titles" }
                        }
                    } else {
                        div { class: "poster-wall",
                            for (index, item) in results_snapshot.iter().cloned().enumerate() {
                                {
                                    let poster = poster_url(&item, "w342");
                                    let rating = if item.vote_average > 0.0 { format!("{:.1}", item.vote_average) } else { "—".into() };
                                    let item_title = item.display_title().to_string();
                                    let year = item.year().to_string();
                                    let is_saved = active.lib.list.iter().any(|saved| saved.library_key() == item.library_key());
                                    rsx! {
                                        button {
                                            key: "{item.id}",
                                            class: "poster-card",
                                            style: "animation-delay:{index}ms",
                                            onclick: {
                                                let mut selected = selected;
                                                let mut details = details;
                                                let mut seasons = seasons;
                                                let mut episodes = episodes;
                                                let mut chosen_season = chosen_season;
                                                let mut chosen_episode = chosen_episode;
                                                move |_| {
                                                    selected.set(Some(item.clone()));
                                                    details.set(None);
                                                    seasons.set(Vec::new());
                                                    episodes.set(Vec::new());
                                                    chosen_season.set(1);
                                                    chosen_episode.set(1);
                                                    let item = item.clone();
                                                    spawn(async move {
                                                        match load_details(&item).await {
                                                            Ok(value) => {
                                                                let parsed = crate::api::parse_seasons(&value);
                                                                if item.kind() == "tv" {
                                                                    seasons.set(parsed.clone());
                                                                    if let Some(first) = parsed.iter().find(|season| season.season_number > 0).or(parsed.first()) {
                                                                        chosen_season.set(first.season_number);
                                                                        if let Ok(found) = load_season(item.id, first.season_number).await {
                                                                            if let Some(episode) = found.first() { chosen_episode.set(episode.episode_number); }
                                                                            episodes.set(found);
                                                                        }
                                                                    }
                                                                }
                                                                details.set(Some(value));
                                                            }
                                                            Err(error) => status.set(error),
                                                        }
                                                    });
                                                }
                                            },
                                            if !poster.is_empty() { img { src: "{poster}", alt: "{item_title} poster", loading: "lazy" } }
                                            div { class: "poster-vignette" }
                                            span { class: "poster-rating", "★ {rating}" }
                                            if is_saved { span { class: "saved-indicator", "Saved" } }
                                            div { class: "poster-caption",
                                                strong { "{item_title}" }
                                                span { "{year}" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                section { class: "list-stage glass-panel",
                    div { class: "list-heading", h1 { "Explore" } p { "A considered collection of films and series." } }
                    if results_snapshot.is_empty() {
                        div { class: "list-empty", "{status}" }
                    } else {
                        div { class: "title-list",
                            for item in results_snapshot.iter().cloned() {
                                {
                                    let poster = poster_url(&item, "w92");
                                    let label = item.display_title().to_string();
                                    let year = item.year().to_string();
                                    let kind_label = if item.kind() == "tv" { "Series" } else { "Film" };
                                    rsx! {
                                        button { key: "{item.id}", class: "title-row", onclick: move |_| {
                                            selected.set(Some(item.clone()));
                                            details.set(None);
                                            let item = item.clone();
                                            spawn(async move {
                                                match load_details(&item).await {
                                                    Ok(value) => {
                                                        let parsed = crate::api::parse_seasons(&value);
                                                        seasons.set(parsed.clone());
                                                        if item.kind() == "tv" {
                                                            if let Some(first) = parsed.iter().find(|season| season.season_number > 0).or(parsed.first()) {
                                                                chosen_season.set(first.season_number);
                                                                if let Ok(found) = load_season(item.id, first.season_number).await {
                                                                    if let Some(ep) = found.first() { chosen_episode.set(ep.episode_number); }
                                                                    episodes.set(found);
                                                                }
                                                            }
                                                        }
                                                        details.set(Some(value));
                                                    }
                                                    Err(error) => status.set(error),
                                                }
                                            });
                                        },
                                            img { src: "{poster}", alt: "", loading: "lazy" }
                                            span { class: "title-row-main",
                                                strong { "{label}" }
                                                small { "{year} · {kind_label}" }
                                            }
                                            span { class: "title-row-rating", "★ {item.vote_average:.1}" }
                                            span { class: "row-arrow", "↗" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if !status().is_empty() && !loading() && !results_snapshot.is_empty() {
                div { class: "status-toast glass-panel", "{status}" }
            }

            if let Some(item) = selected_item.clone() {
                div { class: "modal-scrim", onclick: move |_| { selected.set(None); details.set(None); } }
                section { class: "detail-modal glass-panel",
                    button { class: "close-button detail-close", onclick: move |_| { selected.set(None); details.set(None); }, "×" }
                    div { class: "detail-backdrop", style: if item.backdrop_path.is_empty() { String::new() } else { format!("background-image:linear-gradient(0deg,rgba(7,8,12,.98),rgba(7,8,12,.18)),url('{}')", item.backdrop_url("w1280")) } }
                    div { class: "detail-content",
                        div { class: "detail-poster-wrap",
                            if !item.poster_path.is_empty() { img { class: "detail-poster", src: "{item.poster_url(\"w500\")}", alt: "{item.display_title()} poster" } }
                        }
                        div { class: "detail-copy",
                            div { class: "eyebrow", if item.kind() == "tv" { "SERIES" } else { "FEATURE FILM" } }
                            h1 { "{title_year}" }
                            if !tagline.is_empty() { p { class: "detail-tagline", "“{tagline}”" } }
                            div { class: "detail-meta",
                                span { "★ {item.vote_average:.1}" }
                                if !item.year().is_empty() { span { "{item.year()}" } }
                                if !runtime.is_empty() { span { "{runtime}" } }
                                span { if item.kind() == "tv" { "TV" } else { "Movie" } }
                            }
                            p { class: "detail-overview", "{overview}" }
                            if !detail_genres.is_empty() { div { class: "genre-tags", "{detail_genres}" } }
                            if item.kind() == "tv" && !seasons.read().is_empty() {
                                div { class: "episode-pickers",
                                    label { "Season",
                                        select { value: "{chosen_season}", onchange: move |event| {
                                            let season = event.value().parse::<u32>().unwrap_or(1);
                                            chosen_season.set(season);
                                            let id = item.id;
                                            spawn(async move {
                                                if let Ok(found) = load_season(id, season).await {
                                                    if let Some(ep) = found.first() { chosen_episode.set(ep.episode_number); }
                                                    episodes.set(found);
                                                }
                                            });
                                        },
                                            for season in details_seasons.iter() {
                                                option { value: "{season.season_number}", "{season.name}" }
                                            }
                                        }
                                    }
                                    label { "Episode",
                                        select { value: "{chosen_episode}", onchange: move |event| chosen_episode.set(event.value().parse().unwrap_or(1)),
                                            for episode in episodes.read().iter() {
                                                option { value: "{episode.episode_number}", "E{episode.episode_number} · {episode.name}" }
                                            }
                                        }
                                    }
                                }
                            }
                            div { class: "detail-actions",
                                button { class: "button-primary play-button", onclick: move |_| {
                                    if let Some(mut playable) = selected_for_play.clone() {
                                        if playable.kind() == "tv" {
                                            playable.season_number = chosen_season();
                                            playable.episode_number = chosen_episode();
                                        }
                                        begin_playback(&playable, state, player, config, session);
                                    }
                                }, "▶  {detail_play_label}" }
                                button { class: "button-glass", onclick: move |_| {
                                    if let Some(target) = selected_for_watchlist.clone() {
                                        state.with_mut(|current| {
                                            let active_id = current.active_profile_id.clone();
                                            if let Some(profile) = current.profiles.iter_mut().find(|p| p.id == active_id) {
                                                if profile.lib.list.iter().any(|saved| saved.library_key() == target.library_key()) {
                                                    profile.lib.list.retain(|saved| saved.library_key() != target.library_key());
                                                } else {
                                                    profile.lib.list.insert(0, target.clone());
                                                }
                                            }
                                        });
                                        persist(state, config, session);
                                    }
                                }, if active.lib.list.iter().any(|saved| saved.library_key() == item.library_key()) { "✓  In watchlist" } else { "+  Watchlist" } }
                                button { class: "button-glass", title: share_feedback, onclick: move |_| {
                                    if let Some(target) = selected_for_share.clone() {
                                        let url = share_url(&target);
                                        if let Some(w) = window() {
                                            let _ = w.navigator().clipboard().write_text(&url);
                                        }
                                        status.set("Share link copied".into());
                                    }
                                }, "↗  Share" }
                            }
                            if !director.is_empty() { p { class: "detail-credit", "Directed by {director}" } }
                            if !trailer.is_empty() { a { class: "trailer-link", href: "https://www.youtube.com/watch?v={trailer}", target: "_blank", rel: "noopener noreferrer", "Watch trailer ↗" } }
                        }
                    }
                    if !cast.is_empty() {
                        div { class: "cast-section",
                            div { class: "section-eyebrow", "THE PEOPLE" }
                            div { class: "cast-strip",
                                for person in cast.iter().take(12) {
                                    div { class: "cast-person",
                                        if !person.profile_path.is_empty() {
                                            img { src: "https://image.tmdb.org/t/p/w185{person.profile_path}", alt: "{person.name}", loading: "lazy" }
                                        } else { div { class: "cast-placeholder", "✦" } }
                                        strong { "{person.name}" }
                                        small { "{person.character}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if let Some(item) = player_item.clone() {
                div { class: "player-overlay",
                    div { class: "player-topbar glass-panel",
                        div { strong { "{item.display_title()}" } small { if item.kind() == "tv" { "Season {item.season_number} · Episode {item.episode_number}" } else { "Now playing" } } }
                        button { class: "close-button player-close", onclick: move |_| {
                            if let Some(current) = player.read().clone() {
                                let mut store = state;
                                store.with_mut(|data| set_progress(data, &current, current.t, current.d, current.done));
                                persist(store, config, session);
                            }
                            player.set(None);
                        }, "×" }
                    }
                    iframe { class: "player-frame", src: "{player_src}", title: "Reel video player", allow: "autoplay; fullscreen; picture-in-picture", allowfullscreen: true }
                }
            }

            if overlay() == "library" {
                div { class: "modal-scrim", onclick: move |_| overlay.set(String::new()) }
                section { class: "side-sheet glass-panel",
                    div { class: "panel-heading",
                        div { small { "YOUR PERSONAL COLLECTION" } h2 { "Library" } }
                        button { class: "close-button", onclick: move |_| overlay.set(String::new()), "×" }
                    }
                    div { class: "library-tabs",
                        button { class: if library_tab() == "list" { "active" } else { "" }, onclick: move |_| library_tab.set("list".into()), "Watchlist · {list_count}" }
                        button { class: if library_tab() == "hist" { "active" } else { "" }, onclick: move |_| library_tab.set("hist".into()), "History · {history_count}" }
                        button { class: if library_tab() == "prog" { "active" } else { "" }, onclick: move |_| library_tab.set("prog".into()), "Progress · {progress_values.len()}" }
                    }
                    div { class: "library-stats",
                        div { strong { "{progress_values.len()}" } small { "Tracked" } }
                        div { strong { "{completed_count}" } small { "Finished" } }
                        div { strong { "{minutes_watched}" } small { "Minutes watched" } }
                    }
                    div { class: "library-items",
                        if library_tab() == "list" {
                            if active.lib.list.is_empty() { p { class: "empty-copy", "Save a title from its detail page and it will appear here." } }
                            for item in active.lib.list.iter().cloned() {
                                LibraryRow { item, action: "Remove", action_key: "list", state, config, session, player, selected, details, overlay }
                            }
                        } else if library_tab() == "hist" {
                            if active.lib.hist.is_empty() { p { class: "empty-copy", "The titles you play will appear here." } }
                            for item in active.lib.hist.iter().cloned() {
                                LibraryRow { item, action: "Play again", action_key: "history", state, config, session, player, selected, details, overlay }
                            }
                        } else {
                            if progress_values.is_empty() { p { class: "empty-copy", "Playback progress will appear here as you watch." } }
                            for item in progress_values.iter().cloned() {
                                {
                                    let progress_action = if item.done { "Finished" } else { "Resume" };
                                    rsx! {
                                        LibraryRow { item, action: progress_action, action_key: "progress", state, config, session, player, selected, details, overlay }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if overlay() == "settings" {
                div { class: "modal-scrim", onclick: move |_| overlay.set(String::new()) }
                section { class: "side-sheet settings-sheet glass-panel",
                    div { class: "panel-heading",
                        div { small { "MAKE REEL YOURS" } h2 { "Preferences" } }
                        button { class: "close-button", onclick: move |_| overlay.set(String::new()), "×" }
                    }
                    div { class: "settings-content",
                        div { class: "setting-group",
                            h3 { "Appearance" }
                            div { class: "setting-line",
                                span { "Theme" }
                                div { class: "segmented",
                                    button { class: if prefs.theme == "dark" { "active" } else { "" }, onclick: move |_| {
                                        state.with_mut(|s| s.settings.theme = "dark".into()); persist(state, config, session);
                                    }, "Dark" }
                                    button { class: if prefs.theme == "light" { "active" } else { "" }, onclick: move |_| {
                                        state.with_mut(|s| s.settings.theme = "light".into()); persist(state, config, session);
                                    }, "Light" }
                                }
                            }
                            div { class: "setting-line",
                                span { "Accent colour" }
                                input { class: "color-picker", r#type: "color", value: "{prefs.accent}", oninput: move |event| {
                                    let value = event.value();
                                    state.with_mut(|s| s.settings.accent = value);
                                    persist(state, config, session);
                                } }
                            }
                            div { class: "setting-line",
                                span { "Typography" }
                                select { value: "{prefs.font}", onchange: move |event| {
                                    let value = event.value(); state.with_mut(|s| s.settings.font = value); persist(state, config, session);
                                },
                                    option { value: "geist", "Geist" }
                                    option { value: "inter", "Inter" }
                                    option { value: "system", "System" }
                                }
                            }
                            div { class: "setting-line",
                                span { "Density" }
                                select { value: "{prefs.density}", onchange: move |event| {
                                    let value = event.value(); state.with_mut(|s| s.settings.density = value); persist(state, config, session);
                                },
                                    option { value: "comfortable", "Comfortable" }
                                    option { value: "compact", "Compact" }
                                }
                            }
                            div { class: "setting-line",
                                span { "Poster scale" }
                                input { r#type: "range", min: "0.75", max: "1.25", step: "0.05", value: "{prefs.poster_size}", oninput: move |event| {
                                    let value = event.value().parse().unwrap_or(1.0);
                                    state.with_mut(|s| s.settings.poster_size = value); persist(state, config, session);
                                } }
                            }
                        }
                        div { class: "setting-group",
                            h3 { "Discover" }
                            p { class: "setting-hint", "Choose the genres that should influence your For you ranking." }
                            div { class: "favorite-genres",
                                for item in genres_snapshot.iter().cloned() {
                                    button { class: if active.favorites.contains(&item.id) { "favorite-chip active" } else { "favorite-chip" },
                                        onclick: move |_| {
                                            state.with_mut(|s| {
                                                let active_id = s.active_profile_id.clone();
                                                if let Some(profile) = s.profiles.iter_mut().find(|p| p.id == active_id) {
                                                    if profile.favorites.contains(&item.id) { profile.favorites.retain(|id| *id != item.id); }
                                                    else { profile.favorites.push(item.id); }
                                                }
                                                s.settings.favorites = s.profiles.iter()
                                                    .find(|profile| profile.id == s.active_profile_id)
                                                    .map(|profile| profile.favorites.clone())
                                                    .unwrap_or_default();
                                            });
                                            persist(state, config, session);
                                        },
                                        "{item.name}"
                                    }
                                }
                            }
                        }
                        div { class: "setting-group account-group",
                            h3 { "Account & sync" }
                            if let Some(auth) = signed_in.clone() {
                                div { class: "account-summary",
                                    span { class: "account-dot" }
                                    div { strong { if auth.email.is_empty() { "Connected account" } else { "{auth.email}" } }
                                        small { "Synced with Supabase · {auth.provider}" }
                                    }
                                }
                                button { class: "button-subtle", onclick: move |_| {
                                    let auth = session.read().clone();
                                    let public_config = config.read().clone();
                                    clear_session();
                                    session.set(None);
                                    let guest_state = restore_guest_backup();
                                    state.set(guest_state.clone());
                                    save_local_state(&guest_state);
                                    clear_guest_backup();
                                    media_type.set(guest_state.settings.media_type.clone());
                                    sort.set(guest_state.settings.sort.clone());
                                    view.set(guest_state.settings.default_view.clone());
                                    let guest_profile = guest_state.active_profile();
                                    queue_discovery(
                                        results, loading, status, media_type(), query(), sort(), genre(),
                                        year_from(), year_to(), rating(), guest_profile.favorites,
                                    );
                                    auth_status.set("Signed out. Restored this device's Guest profiles and library.".into());
                                    overlay.set(String::new());
                                    if let Some(auth) = auth {
                                        spawn(async move {
                                            if let Err(error) = sign_out(&public_config, &auth).await {
                                                web_sys::console::warn_1(&format!("Remote sign-out: {error}").into());
                                            }
                                        });
                                    }
                                }, "Sign out" }
                            } else if auth_configured {
                                p { class: "setting-hint", "Sign in to sync profiles, watchlists and progress across your devices." }
                                div { class: "auth-buttons",
                                    button { class: "button-glass", onclick: move |_| start_oauth("google", config, state, auth_status), "Continue with Google" }
                                    button { class: "button-glass", onclick: move |_| start_oauth("discord", config, state, auth_status), "Continue with Discord" }
                                }
                            } else {
                                p { class: "setting-hint", "Guest mode is ready. Add Supabase settings to enable Google and Discord sync." }
                            }
                            if !auth_status().is_empty() { p { class: "auth-status", "{auth_status}" } }
                        }
                        div { class: "setting-group",
                            h3 { "Active profile" }
                            div { class: "profile-edit-line",
                                input { value: "{profile_name_edit}", placeholder: "{active.name}", maxlength: "24", oninput: move |event| profile_name_edit.set(event.value()) }
                                button { class: "button-glass", onclick: move |_| {
                                    let new_name = profile_name_edit().trim().to_string();
                                    if !new_name.is_empty() {
                                        state.with_mut(|s| {
                                            let id = s.active_profile_id.clone();
                                            let name = new_name.chars().take(24).collect::<String>();
                                            if let Some(p) = s.profiles.iter_mut().find(|p| p.id == id) {
                                                p.name = name.clone();
                                            }
                                            s.settings.profile_name = name;
                                        });
                                        persist(state, config, session);
                                    }
                                }, "Save name" }
                            }
                            button { class: "button-subtle danger", onclick: move |_| {
                                state.with_mut(|s| {
                                    let id = s.active_profile_id.clone();
                                    if s.profiles.len() > 1 {
                                        s.profiles.retain(|p| p.id != id);
                                        s.active_profile_id = s.profiles[0].id.clone();
                                        let p = s.active_profile();
                                        s.settings.profile_name = p.name;
                                        s.settings.favorites = p.favorites;
                                    } else {
                                        if let Some(p) = s.profiles.first_mut() { p.lib = Library::default(); }
                                    }
                                });
                                persist(state, config, session);
                            }, "Remove profile / clear local library" }
                        }
                    }
                }
            }

            if overlay() == "profiles" {
                div { class: "modal-scrim", onclick: move |_| overlay.set(String::new()) }
                section { class: "profile-sheet glass-panel",
                    div { class: "panel-heading",
                        div { small { "WHO'S WATCHING?" } h2 { "Choose a profile" } }
                        button { class: "close-button", onclick: move |_| overlay.set(String::new()), "×" }
                    }
                    div { class: "profile-grid",
                        for profile in state.read().profiles.iter().cloned() {
                            button { class: if profile.id == state.read().active_profile_id { "profile-card active" } else { "profile-card" },
                                onclick: move |_| {
                                    state.with_mut(|s| {
                                        s.active_profile_id = profile.id.clone();
                                        let selected = s.active_profile();
                                        s.settings.profile_name = selected.name;
                                        s.settings.profile_note = selected.note;
                                        s.settings.favorites = selected.favorites;
                                    });
                                    persist(state, config, session);
                                    profile_name_edit.set(String::new());
                                    overlay.set(String::new());
                                    let current = state.read().active_profile();
                                    queue_discovery(results, loading, status, media_type(), query(), sort(), genre(), year_from(), year_to(), rating(), current.favorites);
                                },
                                span { class: "profile-avatar-large", "{profile.name.chars().next().unwrap_or('G')}" }
                                strong { "{profile.name}" }
                                small { "{profile.lib.list.len()} saved titles" }
                            }
                        }
                    }
                    if state.read().profiles.len() < 8 {
                        button { class: "add-profile-button", onclick: move |_| {
                            let id = format!("profile-{}", timestamp());
                            let name = format!("Profile {}", state.read().profiles.len() + 1);
                            if state.read().profiles.len() >= 8 { return; }
                            state.with_mut(|s| {
                                s.profiles.push(Profile { id: id.clone(), name: name.clone(), ..Profile::default() });
                                s.active_profile_id = id;
                                s.settings.profile_name = name;
                                s.settings.favorites.clear();
                            });
                            persist(state, config, session);
                            overlay.set(String::new());
                        }, "+  Add profile" }
                    }
                }
            }

            footer { class: "bottom-note",
                span { "A little more cinema in your day." }
                span { class: "footer-mark", "REEL  /  {active.name.to_uppercase()}" }
            }
        }
    }
}

#[component]
fn LibraryRow(
    item: MediaItem,
    action: String,
    action_key: String,
    state: Signal<LocalState>,
    config: Signal<AppConfig>,
    session: Signal<Option<AuthSession>>,
    player: Signal<Option<MediaItem>>,
    selected: Signal<Option<MediaItem>>,
    details: Signal<Option<Value>>,
    overlay: Signal<String>,
) -> Element {
    let cover = item.poster_url("w92");
    let title = item.display_title().to_string();
    let subtitle = if item.kind() == "tv" {
        format!("TV · {} · S{} E{}", item.year(), item.season_number, item.episode_number)
    } else {
        format!("Film · {}", item.year())
    };
    let item_for_play = item.clone();
    let item_for_remove = item.clone();
    let progress_width = if item.done { 100.0 } else if item.d > 0.0 {
        (item.t / item.d * 100.0).clamp(0.0, 100.0)
    } else { 0.0 };
    rsx! {
        div { class: "library-row",
            if !cover.is_empty() { img { src: "{cover}", alt: "", loading: "lazy" } }
            div { class: "library-row-copy",
                strong { "{title}" }
                small { "{subtitle}" }
                if action_key == "progress" {
                    div { class: "progress-track",
                        span { style: "width:{progress_width}%" }
                    }
                }
            }
            div { class: "library-row-actions",
                if action_key != "list" || action != "Finished" {
                    button { class: "row-action", onclick: move |_| {
                        if action_key == "list" {
                            let mut store = state;
                            store.with_mut(|current| {
                                let active_id = current.active_profile_id.clone();
                                if let Some(profile) = current.profiles.iter_mut().find(|p| p.id == active_id) {
                                    profile.lib.list.retain(|saved| saved.library_key() != item_for_remove.library_key());
                                }
                            });
                            persist(store, config, session);
                        } else {
                            begin_playback(&item_for_play, state, player, config, session);
                            overlay.set(String::new());
                        }
                    }, "{action}" }
                }
            }
        }
    }
}