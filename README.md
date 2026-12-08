# Reel

Reel is a movie and TV discovery app. The Rust/Dioxus implementation lives in `rust/` and is deployed as a static WebAssembly frontend with Netlify Functions for its server-side API routes.

## Netlify deployment (Rust app)

Connect this repository to Netlify and set the production branch to `main`. The root `netlify.toml` contains the build and publish settings:

- Build command installs the stable Rust toolchain, the `wasm32-unknown-unknown` target and Dioxus CLI, then runs `dx build --platform web --release` from `rust/`. Dioxus CLI 0.7 writes its default web output to `rust/dist`; do not pass the removed `--out-dir` option.
- Publish directory: `rust/dist`.
- Functions directory: `netlify/functions`.
- Node.js runtime: 22.

Add these environment variables in **Netlify → Site configuration → Environment variables** (and make them available to production, deploy previews and branch deploys as appropriate):

| Variable | Required | Purpose |
| --- | --- | --- |
| `TMDB_API_KEY` | Yes | Private TMDB key used only by the Netlify Functions proxy and share metadata handler |
| `SUPABASE_URL` | For cloud accounts | Supabase project URL |
| `SUPABASE_ANON_KEY` | For cloud accounts | Browser-safe Supabase anon/publishable key; never use `service_role` |
| `SUPABASE_PUBLISHABLE_KEY` | Alternative | Used if `SUPABASE_ANON_KEY` is not set |
| `HOST_URL` | Recommended | Canonical public origin for share metadata, e.g. `https://your-site.netlify.app` |

The `/api/config` and `/api/tmdb` routes are rewritten to Netlify Functions. Movie and TV share URLs are handled by `netlify/functions/share.mjs`, which returns crawler-readable Open Graph/Twitter metadata and then loads the app. The final catch-all rewrite serves the Dioxus SPA for client-side routes.

**Important:** The TMDB key stays in Netlify's server-side environment and is not compiled into WebAssembly. Keep Supabase Row Level Security enabled and run `supabase/schema.sql` in the Supabase SQL editor. Configure Google/Discord OAuth providers and allowed redirect URLs in Supabase Auth; add your deployed Netlify origin to the allowed redirect URLs.

After changing the build configuration, trigger a fresh deploy. A successful build only confirms compilation; verify discovery, details, playback, sign-in, cloud sync and share previews in a browser before switching production traffic.

## Local Rust development

Requirements: stable Rust, the `wasm32-unknown-unknown` target and Dioxus CLI.

```sh
rustup target add wasm32-unknown-unknown
cargo install dioxus-cli --locked
cd rust
cp .env.example .env
# Set TMDB_API_KEY, SUPABASE_URL and SUPABASE_ANON_KEY in rust/.env
dx serve --platform web
```

For the Axum container server instead of Netlify, build the web assets with `dx build --platform web --release`, then run `cargo run --release` from `rust/`. The root Dockerfile builds both the Dioxus assets and Axum server.

## Compatibility and verification

The Rust app imports Reel's existing localStorage keys and uses the existing `reel_account_state` table with authenticated-user RLS. The first Rust port covers discovery/search, filters, poster/list views, title details, TV seasons/episodes, CineSrc playback and progress, profile-scoped library data, appearance preferences, OAuth, cloud sync and share links.

This is not yet a verified behavioral lift of every legacy interaction: profile avatar upload/edit and the original Three.js camera/drag wall still need parity work. Run `cargo fmt --all`, `cargo test`, `cargo check` and `cargo check --target wasm32-unknown-unknown`; the live Netlify environment also needs browser smoke tests with real service credentials.
