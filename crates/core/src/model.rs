use crate::tr;
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Pourquoi une PR apparaît dans la liste. L'ordre définit l'ordre d'affichage des groupes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Reason {
    ReviewRequested,
    Mentioned,
    Favorite,
}

impl Reason {
    pub fn label(self) -> &'static str {
        use crate::i18n::pick;
        match self {
            Reason::ReviewRequested => pick("Review requested", "Revue demandée"),
            Reason::Mentioned => pick("Mentioned", "Mentionné"),
            Reason::Favorite => pick("Favorite repos", "Repos favoris"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CiState {
    Success,
    Pending,
    Failure,
    /// Pas de CI configurée sur le dernier commit
    None,
}

impl CiState {
    pub(crate) fn from_rollup(state: Option<&str>) -> Self {
        match state {
            Some("SUCCESS") => CiState::Success,
            Some("PENDING" | "EXPECTED") => CiState::Pending,
            Some("FAILURE" | "ERROR") => CiState::Failure,
            _ => CiState::None,
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            CiState::Success => "✓",
            CiState::Pending => "…",
            CiState::Failure => "✗",
            CiState::None => "–",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PullRequest {
    /// ID de nœud GraphQL, stable et unique : c'est la clé utilisée partout.
    pub id: String,
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub author: String,
    pub additions: u64,
    pub deletions: u64,
    pub created_at: DateTime<Utc>,
    /// SHA du dernier commit : sert à faire réapparaître une PR masquée après un push.
    pub head_sha: String,
    pub ci: CiState,
    pub is_draft: bool,
    /// Trié, sans doublon.
    pub reasons: Vec<Reason>,
}

impl PullRequest {
    pub fn reference(&self) -> String {
        format!("{}#{}", self.repo, self.number)
    }

    /// Raison principale (pour le groupement dans l'UI).
    pub fn primary_reason(&self) -> Reason {
        self.reasons.first().copied().unwrap_or(Reason::Favorite)
    }
}

/// Référence vers une PR : `owner/repo#123` ou `https://github.com/owner/repo/pull/123`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrRef {
    pub owner: String,
    pub name: String,
    pub number: u64,
}

impl FromStr for PrRef {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        let s = s.trim();
        let (repo, number) = if let Some(rest) = s
            .strip_prefix("https://github.com/")
            .or_else(|| s.strip_prefix("github.com/"))
        {
            let parts: Vec<&str> = rest.trim_end_matches('/').split('/').collect();
            match parts.as_slice() {
                [owner, name, "pull", n, ..] => (format!("{owner}/{name}"), *n),
                _ => bail!(tr!("unrecognized PR URL: {s}", "URL de PR non reconnue : {s}")),
            }
        } else {
            let (repo, n) = s
                .split_once('#')
                .with_context(|| tr!("expected owner/repo#123, got: {s}", "format attendu owner/repo#123, reçu : {s}"))?;
            (repo.to_string(), n)
        };
        let (owner, name) = repo
            .split_once('/')
            .filter(|(o, n)| !o.is_empty() && !n.is_empty() && !n.contains('/'))
            .with_context(|| tr!("invalid repo: {repo}", "repo invalide : {repo}"))?;
        let number = number
            .parse()
            .with_context(|| tr!("invalid PR number: {number}", "numéro de PR invalide : {number}"))?;
        Ok(PrRef { owner: owner.into(), name: name.into(), number })
    }
}

impl fmt::Display for PrRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}#{}", self.owner, self.name, self.number)
    }
}

/// « 12 min », « 3 h », « 2 d » : l'âge affiché dans la liste.
pub fn human_age(since: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let mins = (now - since).num_minutes().max(0);
    match mins {
        0 => tr!("just now", "à l'instant"),
        1..=59 => format!("{mins} min"),
        60..=1439 => format!("{} h", mins / 60),
        _ => tr!("{} d", "{} j", mins / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_short_ref() {
        let r: PrRef = "botify/crawler#1842".parse().unwrap();
        assert_eq!(r, PrRef { owner: "botify".into(), name: "crawler".into(), number: 1842 });
    }

    #[test]
    fn parses_url_ref() {
        let r: PrRef = "https://github.com/botify/crawler/pull/1842/files".parse().unwrap();
        assert_eq!(r.to_string(), "botify/crawler#1842");
    }

    #[test]
    fn rejects_garbage() {
        assert!("crawler#12".parse::<PrRef>().is_err());
        assert!("botify/crawler".parse::<PrRef>().is_err());
        assert!("botify/crawler#abc".parse::<PrRef>().is_err());
    }

    #[test]
    fn ages() {
        let now = Utc::now();
        assert_eq!(human_age(now - chrono::Duration::minutes(12), now), "12 min");
        assert_eq!(human_age(now - chrono::Duration::hours(3), now), "3 h");
        assert_eq!(human_age(now - chrono::Duration::days(2), now), "2 d");
    }
}
