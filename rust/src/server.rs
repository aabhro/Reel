use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    http::{header, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde::Serialize;
use serde_json::json;
use std::{collections::HashMap, env, sync::Arc};
use tower_http::{services::{ServeDir, ServeFile}, trace::TraceLayer};

#[derive(Clone)]
struct AppState {
    tmdb_key: String,
    supabase_url: String,
    supabase_anon_key: String,
    host_url: String,
    http: reqwest::Client,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PublicConfig {
    supabase_url: String,
    supabase_anon_key: String,
    host_url: String,
    auth_configured: bool,
}

fn origin(value: &str) -> String {
    reqwest::Url::parse(value.trim())
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
        .map(|url| url.origin().ascii_serialization())
        .unwrap_or_default()
}

fn request_origin(headers: &HeaderMap) -> String {
    let host = headers.get("x-forwarded-host")
        .or_else(|| headers.get("host"))
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    let scheme = headers.get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .unwrap_or("http");
    if host.is_empty() || host.contains('/') || host.contains('@') || host.contains(' ') {
        return "http://localhost:8080".into();
    }
    origin(&format!("{}://{}", scheme.trim(), host.trim()))
}

async fn config(State(state): State<Arc<AppState>>) -> Json<PublicConfig> {
    Json(PublicConfig {
        supabase_url: state.supabase_url.clone(),
        supabase_anon_key: state.supabase_anon_key.clone(),
        host_url: state.host_url.clone(),
        auth_configured: !state.supabase_url.is_empty() && !state.supabase_anon_key.is_empty(),
    })
}

fn allowed_tmdb_path(path: &str) -> bool {
    let path = path.trim_start_matches('/');
    let mut segments = path.split('/');
    let first = segments.next().unwrap_or_default();
    if !matches!(first, "search" | "discover" | "genre" | "movie" | "tv" | "trending") {
        return false;
    }
    !path.contains("..") && !path.contains('\\') && segments.all(|segment| {
        !segment.is_empty() && segment.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

async fn tmdb(
    State(state): State<Arc<AppState>>,
    Query(mut query): Query<HashMap<String, String>>,
) -> Response {
    if state.tmdb_key.is_empty() {
        return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error":"TMDB_API_KEY is not configured on the Rust server."}))).into_response();
    }
    let path = query.remove("path").unwrap_or_default();
    if !allowed_tmdb_path(&path) {
        return (StatusCode::BAD_REQUEST, Json(json!({"error":"Unsupported TMDB endpoint."}))).into_response();
    }
    query.remove("api_key");
    let url = format!("https://api.themoviedb.org/3/{}", path.trim_start_matches('/'));
    let response = match state.http.get(url).query(&query).query(&[("api_key", &state.tmdb_key)]).send().await {
        Ok(response) => response,
        Err(_) => return (StatusCode::BAD_GATEWAY, Json(json!({"error":"TMDB request failed."}))).into_response(),
    };
    let status = StatusCode::from_u16(response.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let content_type = response.headers().get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok()).unwrap_or("application/json; charset=utf-8").to_string();
    let body = response.bytes().await.unwrap_or_default();
    let builder = Response::builder().status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "public, max-age=60, s-maxage=300")
        .header("x-content-type-options", "nosniff");
    builder.body(axum::body::Body::from(body)).unwrap_or_else(|_| StatusCode::BAD_GATEWAY.into_response())
}

fn escape_html(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
        .replace('"', "&quot;").replace('\'', "&#39;")
}

async fn share(
    Path((kind, id)): Path<(String, String)>,
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    if !matches!(kind.as_str(), "movie" | "tv") || !id.chars().all(|c| c.is_ascii_digit()) {
        return (StatusCode::BAD_REQUEST, "Invalid Reel share link.").into_response();
    }
    let mut title = if kind == "tv" { "TV show".to_string() } else { "Movie".to_string() };
    let mut overview = String::new();
    let mut artwork = String::new();
    let mut year = String::new();

    if !state.tmdb_key.is_empty() {
        let url = format!("https://api.themoviedb.org/3/{kind}/{id}");
        if let Ok(response) = state.http.get(url)
            .query(&[("api_key", &state.tmdb_key), ("language", &"en-US".to_string())])
            .send().await
        {
            if let Ok(item) = response.json::<serde_json::Value>().await {
                title = item.get("title").or_else(|| item.get("name")).and_then(|v| v.as_str()).unwrap_or(&title).to_string();
                overview = item.get("overview").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                year = item.get("release_date").or_else(|| item.get("first_air_date"))
                    .and_then(|v| v.as_str()).unwrap_or_default().chars().take(4).collect();
                let image_size = if item.get("backdrop_path").and_then(|v| v.as_str()).unwrap_or("").is_empty() { "w780" } else { "w1280" };
                let image_path = item.get("backdrop_path").or_else(|| item.get("poster_path")).and_then(|v| v.as_str()).unwrap_or("");
                if !image_path.is_empty() { artwork = format!("https://image.tmdb.org/t/p/{image_size}{image_path}"); }
            }
        }
    }
    let title_with_year = if year.is_empty() { format!("{title} | Reel") } else { format!("{title} ({year}) | Reel") };
    let description = if overview.trim().is_empty() {
        format!("Discover {} on Reel, the interactive movie and TV library.", title)
    } else {
        format!("Watch on Reel. {}", overview.chars().take(230).collect::<String>())
    };
    let request_host = request_origin(&headers);
    let canonical_origin = if state.host_url.is_empty() { request_host.as_str() } else { &state.host_url };
    let canonical = format!("{canonical_origin}/{kind}/{id}/");
    let image_tags = if artwork.is_empty() { String::new() } else {
        format!("<meta property=\"og:image\" content=\"{}\"><meta name=\"twitter:image\" content=\"{}\">", escape_html(&artwork), escape_html(&artwork))
    };
    let html = format!(r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>{}</title><meta name="description" content="{}"><link rel="canonical" href="{}">
<meta property="og:type" content="video.{}"><meta property="og:site_name" content="Reel">
<meta property="og:title" content="{}"><meta property="og:description" content="{}"><meta property="og:url" content="{}">
{}<meta name="twitter:card" content="summary_large_image"><meta name="twitter:title" content="{}">
<meta name="twitter:description" content="{}"></head>
<body><main><p>REEL</p><h1>{}</h1><p>{}</p><a href="/">Watch on Reel</a></main>
<script>location.replace('/?reel_route={kind}%2F{id}')</script></body></html>"#,
        escape_html(&title_with_year), escape_html(&description), escape_html(&canonical),
        if kind == "tv" { "tv_show" } else { "movie" }, escape_html(&title_with_year),
        escape_html(&description), escape_html(&canonical), image_tags, escape_html(&title_with_year),
        escape_html(&description), escape_html(&title), escape_html(&description)
    );
    let mut response = Html(html).into_response();
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=300, s-maxage=1800"));
    response.headers_mut().insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    response.headers_mut().insert("referrer-policy", HeaderValue::from_static("strict-origin-when-cross-origin"));
    response
}

pub async fn run() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    let state = Arc::new(AppState {
        tmdb_key: env::var("TMDB_API_KEY").unwrap_or_default(),
        supabase_url: env::var("SUPABASE_URL").unwrap_or_default(),
        supabase_anon_key: env::var("SUPABASE_ANON_KEY").or_else(|_| env::var("SUPABASE_PUBLISHABLE_KEY")).unwrap_or_default(),
        host_url: origin(&env::var("HOST_URL").unwrap_or_default()),
        http: reqwest::Client::builder().timeout(std::time::Duration::from_secs(15)).build()?,
    });
    let static_dir = env::var("REEL_STATIC_DIR").unwrap_or_else(|_| "dist".into());
    let index_file = format!("{static_dir}/index.html");
    let app = Router::new()
        .route("/api/config", get(config))
        .route("/api/tmdb", get(tmdb))
        .route("/health", get(|| async { Json(json!({"status":"ok"})) }))
        .route("/{kind}/{id}", get(share))
        .route("/{kind}/{id}/", get(share))
        .fallback_service(ServeDir::new(&static_dir)
            .append_index_html_on_directories(true)
            .not_found_service(ServeFile::new(index_file)))
        .with_state(state)
        .layer(TraceLayer::new_for_http());

    let host = env::var("HOST").unwrap_or_else(|_| "0.0.0.0".into());
    let port = env::var("PORT").unwrap_or_else(|_| "8080".into());
    let listener = tokio::net::TcpListener::bind(format!("{host}:{port}")).await?;
    println!("Reel is listening on http://{host}:{port}");
    axum::serve(listener, app).await?;
    Ok(())
}