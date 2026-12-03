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
        .context("dossier de configuration introuvable")?
        .join("greener"))
}

impl Config {
    pub fn path() -> Result<PathBuf> {
        Ok(app_config_dir()?.join("config.toml"))
    }

    /// Charge la config, ou les valeurs par défaut si le fichier n'existe pas.
    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        match std::fs::read_to_string(&path) {
            Ok(s) => toml::from_str(&s).with_context(|| format!("config invalide : {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("lecture de {}", path.display())),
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
}

fn normalize_repo(s: &str) -> Result<String> {
    let s = s.trim().trim_start_matches("https://github.com/").trim_end_matches('/');
    match s.split_once('/') {
        Some((o, n)) if !o.is_empty() && !n.is_empty() && !n.contains('/') && !s.contains(' ') => Ok(s.to_string()),
        _ => anyhow::bail!("format attendu owner/repo, reçu : {s}"),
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
}
