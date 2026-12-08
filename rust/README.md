# Reel — Rust implementation

This directory contains the Rust/WebAssembly reimplementation of Reel. The UI is authored in Rust with Dioxus and compiled to WebAssembly.

## Deployment options

### Netlify (recommended for the connected GitHub site)

The root `netlify.toml` builds the Dioxus frontend and publishes `rust/dist`. Netlify Functions in `../netlify/functions` provide the API routes, so the Axum server is not started on Netlify.

Set these variables in Netlify:

- `TMDB_API_KEY` — private TMDB key used by the server-side functions.
- `SUPABASE_URL` — Supabase project URL.
- `SUPABASE_ANON_KEY` — browser-safe anon/publishable key (or use `SUPABASE_PUBLISHABLE_KEY`).
- `HOST_URL` — optional canonical origin used in share metadata.

The Netlify build installs stable Rust, the `wasm32-unknown-unknown` target and Dioxus CLI, then runs:

    dx build --platform web --release

Dioxus CLI 0.7 does not accept `--out-dir`; it writes its default web output to the `dist` directory within this project. Netlify publishes that as `rust/dist`.

The public routes `/api/config`, `/api/tmdb`, `/movie/:id` and `/tv/:id` are handled by Netlify Functions. The final SPA rewrite serves the Dioxus app on client-side routes.

### Axum / Docker

The Axum server remains available for container hosting. It serves the compiled web assets, proxies TMDB requests, exposes public Supabase configuration and generates share metadata.

## Local development

Requirements: stable Rust (edition 2024), the `wasm32-unknown-unknown` target and Dioxus CLI.

From this directory:

    rustup target add wasm32-unknown-unknown
    cargo install dioxus-cli --locked
    cp .env.example .env
    # Set TMDB_API_KEY, SUPABASE_URL and SUPABASE_ANON_KEY.
    dx build --platform web --release
    cargo run --release

Open http://localhost:8080. The server exposes `/api/config` and `/api/tmdb`; TMDB credentials never enter the WebAssembly bundle.

Keep Supabase Row Level Security enabled. The Rust client uses the authenticated user's access token for the existing `reel_account_state` table. Run the SQL in `../supabase/schema.sql` in the Supabase SQL editor. OAuth provider client IDs/secrets remain configured in Supabase Auth.

## Data and compatibility

The Rust app imports `mw-profiles`, `mw-active-profile`, `mw-settings` and `mw-lib` from Reel's existing localStorage when no Rust state exists, then writes normalized state back to those compatibility keys. Cloud state continues to use the existing `reel_account_state` table and its RLS policies. The Rust app snapshots local Guest state before OAuth and restores that snapshot after sign-out.

The Rust UI covers discovery/search, movie and TV switching, genre/year/rating/sort filters, poster and list views, title details/cast/trailers, TV season/episode selection, CineSrc playback and resume progress, profile-scoped watchlists/history/progress, profile switching, appearance preferences, Supabase Google/Discord OAuth, cloud sync and share links.

This is a first Rust port, not yet a verified behavioral lift of every legacy interaction. Profile avatar upload/edit flows and the original Three.js camera/drag behavior still need parity work.

## Verification

CI checks native Rust, the wasm32 target, the production Dioxus web bundle and Netlify function syntax. For a live deployment, also smoke-test discovery, detail pages, playback, OAuth, cloud sync and social share previews with real service credentials.
