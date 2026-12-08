# Reel — Rust implementation

This directory contains the Rust/WebAssembly reimplementation of Reel. The UI is authored in Rust with Dioxus and compiled to WebAssembly. An Axum server serves the compiled UI, proxies TMDB requests with the private API key kept server-side, exposes public Supabase configuration, and renders share metadata for movie/TV links.

## Requirements

- Rust stable (edition 2024)
- wasm32-unknown-unknown target
- Dioxus CLI (cargo install dioxus-cli)

## Configure

Copy .env.example to .env in this directory and set:

| Variable | Use |
| --- | --- |
| TMDB_API_KEY | Private TMDB key; read only by Axum |
| SUPABASE_URL | Supabase project URL |
| SUPABASE_ANON_KEY | Browser-safe publishable/anon key; never use service_role |
| HOST_URL | Optional canonical public origin |
| HOST / PORT | Axum listener (defaults to 0.0.0.0:8080) |
| REEL_STATIC_DIR | Built web asset directory (defaults to dist) |

Keep Supabase Row Level Security enabled. The Rust client uses the authenticated user's access token for the existing reel_account_state table. Run the SQL in ../supabase/schema.sql in the Supabase SQL editor.

OAuth provider client IDs/secrets remain configured in Supabase Auth. Reel only receives the public project URL and anon/publishable key.

## Build and run

From the repository root:

    cd rust
    rustup target add wasm32-unknown-unknown
    cargo install dioxus-cli
    cp .env.example .env
    # Edit .env and set the service credentials.
    dx build --platform web --release --out-dir dist
    cargo run --release

Open http://localhost:8080. The server exposes /api/config and /api/tmdb; TMDB credentials never enter the WebAssembly bundle. The /movie/:id/ and /tv/:id/ routes return social metadata and then open that title in the app.

The Dockerfile at the repository root builds both the WebAssembly frontend and Axum server. A container deployment is the intended target. The existing Netlify setup still serves the original JavaScript app; it is intentionally not cut over by this branch.

## Data and compatibility

The Rust app imports mw-profiles, mw-active-profile, mw-settings and mw-lib from Reel's existing localStorage when no Rust state exists, then writes normalized state back to those compatibility keys. Cloud state continues to use the existing reel_account_state table and its RLS policies. The Rust app snapshots local Guest state before OAuth and restores that snapshot after sign-out.

The Rust UI covers discovery/search, movie and TV switching, genre/year/rating/sort filters, a poster gallery and list view, title detail metadata/cast/trailers, TV season/episode selection, CineSrc playback and resume progress, profile-scoped watchlists/history/progress, profile switching, appearance preferences, Supabase Google/Discord OAuth, and share links. This is a first Rust port, not yet a verified behavioral lift of every legacy interaction. In particular, profile avatar upload/edit flows and the original Three.js camera/drag behavior still need parity work.

## Verification

CI checks the native Axum target and the wasm32-unknown-unknown target. Run:

    cargo fmt --all
    cargo test
    cargo check
    cargo check --target wasm32-unknown-unknown

TMDB, OAuth and CineSrc require real service configuration and should be smoke-tested in a browser after deployment.