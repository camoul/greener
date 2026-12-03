use crate::tr;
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
    match gh_command().args(["auth", "token"]).output() {
        Ok(out) if out.status.success() => {
            let t = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if t.is_empty() {
                bail!(tr!(
                    "`gh auth token` returned no token. Run `gh auth login`.",
                    "`gh auth token` n'a renvoyé aucun token. Lance `gh auth login`."
                ));
            }
            Ok((t, TokenSource::GhCli))
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            bail!(tr!(
                "`gh auth token` failed: {err}. Run `gh auth login`.",
                "`gh auth token` a échoué : {err}. Lance `gh auth login`."
            ))
        }
        Err(_) => bail!(tr!(
            "No GitHub token: install the `gh` CLI and run `gh auth login`, or set GITHUB_TOKEN.",
            "Aucun token GitHub : installe le CLI `gh` et lance `gh auth login`, ou définis GITHUB_TOKEN."
        )),
    }
}

fn gh_command() -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(gh_path());
    // Sans ce drapeau, une app Windows sans console ouvre une fenêtre noire le temps de l'appel.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Une app lancée depuis le Finder ou au démarrage n'hérite pas du PATH du
/// shell : on cherche `gh` aux emplacements habituels avant de s'en remettre au PATH.
fn gh_path() -> String {
    #[cfg(not(windows))]
    let candidates: Vec<std::path::PathBuf> = [
        "/opt/homebrew/bin/gh",
        "/usr/local/bin/gh",
        "/usr/bin/gh",
        "/home/linuxbrew/.linuxbrew/bin/gh",
    ]
    .into_iter()
    .map(Into::into)
    .collect();
    // Installeur officiel (MSI, winget) puis Scoop.
    #[cfg(windows)]
    let candidates: Vec<std::path::PathBuf> = [
        std::env::var_os("ProgramFiles").map(|p| std::path::Path::new(&p).join(r"GitHub CLI\gh.exe")),
        std::env::var_os("LOCALAPPDATA").map(|p| std::path::Path::new(&p).join(r"Programs\GitHub CLI\gh.exe")),
        std::env::var_os("USERPROFILE").map(|p| std::path::Path::new(&p).join(r"scoop\shims\gh.exe")),
    ]
    .into_iter()
    .flatten()
    .collect();
    candidates
        .iter()
        .find(|p| p.exists())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "gh".into())
}
