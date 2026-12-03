use anyhow::{Result, bail};
use serde::Serialize;
use std::process::Command;

/// D'où vient le token (affiché dans les réglages).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "name", rename_all = "snake_case")]
pub enum TokenSource {
    /// Variable d'environnement (nom de la variable)
    Env(String),
    /// `gh auth token`
    GhCli,
}

/// Ordre de recherche du token :
/// 1. `GREENER_GITHUB_TOKEN`, `GH_TOKEN`, `GITHUB_TOKEN`
/// 2. `gh auth token` (le CLI GitHub, qui le lit dans le trousseau)
///
/// Le token n'est jamais écrit sur disque par Greener.
pub fn resolve_token() -> Result<String> {
    resolve_token_with_source().map(|(t, _)| t)
}

pub fn resolve_token_with_source() -> Result<(String, TokenSource)> {
    for var in ["GREENER_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"] {
        if let Ok(t) = std::env::var(var) {
            let t = t.trim();
            if !t.is_empty() {
                return Ok((t.to_string(), TokenSource::Env(var.to_string())));
            }
        }
    }
    match Command::new(gh_path()).args(["auth", "token"]).output() {
        Ok(out) if out.status.success() => {
            let t = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if t.is_empty() {
                bail!("`gh auth token` n'a renvoyé aucun token. Lance `gh auth login`.");
            }
            Ok((t, TokenSource::GhCli))
        }
        Ok(out) => bail!(
            "`gh auth token` a échoué : {}. Lance `gh auth login`.",
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        Err(_) => bail!(
            "Aucun token GitHub : installe le CLI `gh` et lance `gh auth login`, \
             ou définis GITHUB_TOKEN."
        ),
    }
}

/// Une app lancée depuis le Finder ou au démarrage n'hérite pas du PATH du
/// shell : on cherche `gh` aux emplacements habituels avant de s'en remettre au PATH.
fn gh_path() -> String {
    const CANDIDATES: [&str; 4] = [
        "/opt/homebrew/bin/gh",
        "/usr/local/bin/gh",
        "/usr/bin/gh",
        "/home/linuxbrew/.linuxbrew/bin/gh",
    ];
    CANDIDATES
        .iter()
        .find(|p| std::path::Path::new(p).exists())
        .map(|p| p.to_string())
        .unwrap_or_else(|| "gh".into())
}
