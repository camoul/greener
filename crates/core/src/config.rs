use crate::i18n::Lang;
use crate::tr;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub sources: Sources,
    /// `owner/repo`, gérés dans l'app.
    pub favorites: Vec<String>,
    pub poll_interval_secs: u64,
    pub filters: Filters,
    /// Message ajouté à l'approbation (« LGTM »). Vide par défaut.
    pub approve_comment: Option<String>,
    /// Langue de l'interface. Anglais par défaut.
    pub language: Lang,
    /// Ordre des PRs dans la liste, par date d'ouverture.
    pub sort: SortOrder,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortOrder {
    /// La plus récente en premier.
    #[default]
    Newest,
    /// Celle qui attend depuis le plus longtemps en premier.
    Oldest,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sources {
    pub review_requested: bool,
    pub mentions: bool,
    pub favorites: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filters {
    pub skip_drafts: bool,
    pub skip_own: bool,
    /// Masque les PRs que tu as déjà revues (approuvées ou commentées en review).
    pub skip_already_reviewed: bool,
    /// Logins d'auteurs à ignorer, ex. `app/dependabot`.
    pub skip_authors: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            sources: Sources::default(),
            favorites: Vec::new(),
            poll_interval_secs: 120,
            filters: Filters::default(),
            approve_comment: None,
            language: Lang::default(),
            sort: SortOrder::default(),
        }
    }
}

impl Default for Sources {
    fn default() -> Self {
        Sources { review_requested: true, mentions: true, favorites: true }
    }
}

impl Default for Filters {
    fn default() -> Self {
        Filters {
            skip_drafts: true,
            skip_own: true,
            skip_already_reviewed: true,
            skip_authors: Vec::new(),
        }
    }
}

pub fn app_config_dir() -> Result<PathBuf> {
    Ok(dirs::config_dir()
        .with_context(|| tr!("config directory not found", "dossier de configuration introuvable"))?
        .join("greener"))
}

impl Config {
    pub fn path() -> Result<PathBuf> {
        Ok(app_config_dir()?.join("config.toml"))
    }

    /// Charge la config, ou les valeurs par défaut si le fichier n'existe pas.
    /// Un fichier édité à la main est nettoyé comme une config venant de l'app ;
    /// un favori mal formé y est ignoré plutôt que de rejeter tout le fichier.
    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        match std::fs::read_to_string(&path) {
            Ok(s) => {
                let mut cfg: Config = toml::from_str(&s)
                    .with_context(|| tr!("invalid config: {}", "config invalide : {}", path.display()))?;
                cfg.favorites.retain(|f| normalize_repo(f).is_ok());
                cfg.sanitized()
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| tr!("reading {}", "lecture de {}", path.display())),
        }
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path()?;
        crate::store::write_atomic(&path, toml::to_string_pretty(self)?.as_bytes())
    }

    /// Ajoute un favori (`owner/repo`). Renvoie false s'il y était déjà.
    pub fn add_favorite(&mut self, repo: &str) -> Result<bool> {
        let repo = normalize_repo(repo)?;
        if self.favorites.iter().any(|r| r.eq_ignore_ascii_case(&repo)) {
            return Ok(false);
        }
        self.favorites.push(repo);
        self.favorites.sort_by_key(|r| r.to_ascii_lowercase());
        Ok(true)
    }

    pub fn remove_favorite(&mut self, repo: &str) -> bool {
        let before = self.favorites.len();
        self.favorites.retain(|r| !r.eq_ignore_ascii_case(repo.trim()));
        self.favorites.len() != before
    }

    /// Nettoie une config reçue de l'interface : favoris normalisés et dédoublonnés,
    /// auteurs ignorés sans doublon, intervalle borné, message vide → aucun.
    pub fn sanitized(mut self) -> Result<Self> {
        let favorites = std::mem::take(&mut self.favorites);
        for f in favorites {
            self.add_favorite(&f)?;
        }
        let mut authors: Vec<String> = Vec::new();
        for a in self.filters.skip_authors.drain(..) {
            let a = a.trim().trim_start_matches('@').to_string();
            if !a.is_empty() && !a.contains(' ') && !authors.iter().any(|x| x.eq_ignore_ascii_case(&a)) {
                authors.push(a);
            }
        }
        self.filters.skip_authors = authors;
        self.poll_interval_secs = self.poll_interval_secs.clamp(MIN_POLL_SECS, MAX_POLL_SECS);
        self.approve_comment = self
            .approve_comment
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty());
        Ok(self)
    }

    /// Vrai si le changement peut faire apparaître des PRs jusque-là exclues
    /// (sources, favoris, filtres) : la synchro suivante ne doit pas notifier.
    pub fn widens_search(&self, new: &Config) -> bool {
        self.sources != new.sources || self.favorites != new.favorites || self.filters != new.filters
    }
}

pub const MIN_POLL_SECS: u64 = 60;
pub const MAX_POLL_SECS: u64 = 3600;

pub fn normalize_repo(s: &str) -> Result<String> {
    let s = s.trim().trim_start_matches("https://github.com/").trim_end_matches('/');
    match s.split_once('/') {
        Some((o, n)) if !o.is_empty() && !n.is_empty() && !n.contains('/') && !s.contains(' ') => Ok(s.to_string()),
        _ => anyhow::bail!(tr!("expected owner/repo, got: {s}", "format attendu owner/repo, reçu : {s}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_toml_uses_defaults() {
        let c: Config = toml::from_str("favorites = [\"botify/crawler\"]\n[filters]\nskip_drafts = false\n").unwrap();
        assert_eq!(c.favorites, vec!["botify/crawler"]);
        assert!(!c.filters.skip_drafts);
        assert!(c.filters.skip_own);
        assert!(c.sources.mentions);
        assert_eq!(c.poll_interval_secs, 120);
    }

    #[test]
    fn favorites_dedup_and_normalize() {
        let mut c = Config::default();
        assert!(c.add_favorite("https://github.com/botify/crawler/").unwrap());
        assert!(!c.add_favorite("Botify/Crawler").unwrap());
        assert!(c.add_favorite("bad").is_err());
        assert_eq!(c.favorites, vec!["botify/crawler"]);
        assert!(c.remove_favorite("BOTIFY/crawler"));
        assert!(c.favorites.is_empty());
    }

    #[test]
    fn sanitize_from_ui() {
        let mut c = Config {
            favorites: vec!["botify/b".into(), "https://github.com/botify/a/".into(), "Botify/B".into()],
            ..Config::default()
        };
        c.filters.skip_authors = vec![" @dependabot ".into(), "".into(), "DEPENDABOT".into(), "app/renovate".into()];
        c.poll_interval_secs = 5;
        c.approve_comment = Some("   ".into());
        let c = c.sanitized().unwrap();
        assert_eq!(c.favorites, ["botify/a", "botify/b"]);
        assert_eq!(c.filters.skip_authors, ["dependabot", "app/renovate"]);
        assert_eq!(c.poll_interval_secs, MIN_POLL_SECS);
        assert_eq!(c.approve_comment, None);

        let bad = Config { favorites: vec!["pas-un-repo".into()], ..Config::default() };
        assert!(bad.sanitized().is_err());
    }
}
