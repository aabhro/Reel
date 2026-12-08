use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashMap;

fn null_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}


#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct MediaItem {
    pub id: i64,
    #[serde(deserialize_with = "null_string")]
    pub title: String,
    pub name: String,
    #[serde(deserialize_with = "null_string")]
    pub overview: String,
    pub media_type: String,
    #[serde(deserialize_with = "null_string")]
    pub poster_path: String,
    pub backdrop_path: String,
    #[serde(deserialize_with = "null_string")]
    pub release_date: String,
    pub first_air_date: String,
    pub vote_average: f64,
    pub vote_count: u64,
    pub popularity: f64,
    pub genre_ids: Vec<i64>,
    pub season_number: u32,
    pub episode_number: u32,
    pub t: f64,
    pub d: f64,
    pub at: u64,
    pub done: bool,
}

impl MediaItem {
    pub fn display_title(&self) -> &str {
        if !self.title.is_empty() { &self.title }
        else if !self.name.is_empty() { &self.name }
        else { "Untitled" }
    }

    pub fn kind(&self) -> &str {
        if self.media_type == "tv" { "tv" } else { "movie" }
    }

    pub fn year(&self) -> &str {
        let date = if self.kind() == "tv" { &self.first_air_date } else { &self.release_date };
        date.get(..4).filter(|year| year.chars().all(|c| c.is_ascii_digit())).unwrap_or("")
    }

    pub fn library_key(&self) -> String {
        format!("{}:{}", self.kind(), self.id)
    }

    pub fn progress_key(&self) -> String {
        format!("{}:{}:{}:{}", self.kind(), self.id,
            if self.kind() == "tv" { self.season_number.max(1) } else { 0 },
            if self.kind() == "tv" { self.episode_number.max(1) } else { 0 })
    }

    pub fn poster_url(&self, size: &str) -> String {
        if self.poster_path.is_empty() { String::new() }
        else { format!("https://image.tmdb.org/t/p/{size}{}", self.poster_path) }
    }

    pub fn backdrop_url(&self, size: &str) -> String {
        if self.backdrop_path.is_empty() { String::new() }
        else { format!("https://image.tmdb.org/t/p/{size}{}", self.backdrop_path) }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Library {
    pub list: Vec<MediaItem>,
    pub hist: Vec<MediaItem>,
    pub prog: HashMap<String, MediaItem>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub avatar: usize,
    pub avatar_url: Option<String>,
    pub avatar_from_provider: bool,
    pub note: String,
    pub favorites: Vec<i64>,
    pub lib: Library,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            id: "guest".into(),
            name: "Guest".into(),
            avatar: 0,
            avatar_url: None,
            avatar_from_provider: false,
            note: String::new(),
            favorites: Vec::new(),
            lib: Library::default(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub profile_name: String,
    pub profile_note: String,
    pub favorites: Vec<i64>,
    pub theme: String,
    pub accent: String,
    pub sort: String,
    pub media_type: String,
    pub font: String,
    pub density: String,
    pub rows: usize,
    pub poster_size: f64,
    pub sensitivity: f64,
    pub drift: bool,
    pub drift_speed: f64,
    pub show_mini: bool,
    pub show_chips: bool,
    pub show_hint: bool,
    pub motion: String,
    pub default_view: String,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            profile_name: "Guest".into(),
            profile_note: String::new(),
            favorites: Vec::new(),
            theme: "dark".into(),
            accent: "#f5a524".into(),
            sort: "popularity.desc".into(),
            media_type: "movie".into(),
            font: "geist".into(),
            density: "comfortable".into(),
            rows: 3,
            poster_size: 1.0,
            sensitivity: 1.0,
            drift: true,
            drift_speed: 1.0,
            show_mini: true,
            show_chips: true,
            show_hint: true,
            motion: "system".into(),
            default_view: "wall".into(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LocalState {
    pub profiles: Vec<Profile>,
    pub active_profile_id: String,
    pub settings: Preferences,
}

impl LocalState {
    pub fn active_profile(&self) -> Profile {
        self.profiles.iter()
            .find(|profile| profile.id == self.active_profile_id)
            .cloned()
            .or_else(|| self.profiles.first().cloned())
            .unwrap_or_default()
    }

    pub fn normalize(&mut self) {
        self.profiles.truncate(8);
        for (index, profile) in self.profiles.iter_mut().enumerate() {
            if profile.id.trim().is_empty() { profile.id = format!("profile-{index}"); }
            profile.name = profile.name.trim().chars().take(24).collect();
            if profile.name.is_empty() { profile.name = "Guest".into(); }
            profile.avatar %= 8;
            profile.note = profile.note.chars().take(42).collect();
            profile.favorites.sort_unstable();
            profile.favorites.dedup();
            for item in &mut profile.lib.list {
                if item.media_type.is_empty() { item.media_type = "movie".into(); }
            }
            for item in &mut profile.lib.hist {
                if item.media_type.is_empty() { item.media_type = "movie".into(); }
            }
            let old = std::mem::take(&mut profile.lib.prog);
            profile.lib.prog = old.into_values().map(|mut item| {
                if item.media_type.is_empty() { item.media_type = "movie".into(); }
                (item.progress_key(), item)
            }).collect();
        }
        if self.profiles.is_empty() { self.profiles.push(Profile::default()); }
        if !self.profiles.iter().any(|profile| profile.id == self.active_profile_id) {
            self.active_profile_id = self.profiles[0].id.clone();
        }
        if !matches!(self.settings.theme.as_str(), "dark" | "light" | "system") {
            self.settings.theme = "dark".into();
        }
        if !matches!(self.settings.font.as_str(), "geist" | "inter" | "system") {
            self.settings.font = "geist".into();
        }
        if !matches!(self.settings.density.as_str(), "comfortable" | "compact") {
            self.settings.density = "comfortable".into();
        }
        if !matches!(self.settings.default_view.as_str(), "wall" | "list") {
            self.settings.default_view = "wall".into();
        }
        self.settings.rows = self.settings.rows.clamp(2, 5);
        self.settings.poster_size = self.settings.poster_size.clamp(0.75, 1.25);
        self.settings.sensitivity = self.settings.sensitivity.clamp(0.5, 2.0);
        self.settings.drift_speed = self.settings.drift_speed.clamp(0.25, 2.0);
        if !self.settings.accent.starts_with('#') || self.settings.accent.len() != 7 {
            self.settings.accent = "#f5a524".into();
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Genre {
    pub id: i64,
    pub name: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct CastMember {
    #[serde(deserialize_with = "null_string")]
    pub name: String,
    #[serde(deserialize_with = "null_string")]
    pub character: String,
    #[serde(deserialize_with = "null_string")]
    pub profile_path: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Season {
    pub season_number: u32,
    #[serde(deserialize_with = "null_string")]
    pub name: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Episode {
    pub episode_number: u32,
    #[serde(deserialize_with = "null_string")]
    pub name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_keys_keep_movie_and_episode_progress_separate() {
        let movie = MediaItem { id: 42, media_type: "movie".into(), ..MediaItem::default() };
        let episode = MediaItem { id: 42, media_type: "tv".into(), season_number: 2, episode_number: 3, ..MediaItem::default() };
        assert_eq!(movie.library_key(), "movie:42");
        assert_eq!(episode.library_key(), "tv:42");
        assert_eq!(episode.progress_key(), "tv:42:2:3");
    }

    #[test]
    fn local_state_normalizes_profiles_and_preferences() {
        let mut state = LocalState {
            profiles: vec![
                Profile { id: "one".into(), name: "  A very long profile name that is too long  ".into(), avatar: 17, ..Profile::default() },
                Profile { id: "two".into(), name: "Second".into(), ..Profile::default() },
            ],
            active_profile_id: "missing".into(),
            settings: Preferences { rows: 99, poster_size: 9.0, sensitivity: 0.1, drift_speed: 9.0, theme: "invalid".into(), ..Preferences::default() },
        };
        state.normalize();
        assert_eq!(state.active_profile_id, "one");
        assert_eq!(state.profiles[0].name.chars().count(), 24);
        assert_eq!(state.profiles[0].avatar, 1);
        assert_eq!(state.settings.rows, 5);
        assert_eq!(state.settings.poster_size, 1.25);
        assert_eq!(state.settings.sensitivity, 0.5);
        assert_eq!(state.settings.drift_speed, 2.0);
        assert_eq!(state.settings.theme, "dark");
    }

    #[test]
    fn profile_limit_is_eight() {
        let mut state = LocalState {
            profiles: (0..12).map(|n| Profile { id: format!("p{n}"), ..Profile::default() }).collect(),
            active_profile_id: "p0".into(),
            ..LocalState::default()
        };
        state.normalize();
        assert_eq!(state.profiles.len(), 8);
    }
}
