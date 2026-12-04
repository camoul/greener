use crate::model::PullRequest;
use crate::tr;
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// État local persistant. Rien de tout ça n'est envoyé à GitHub.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// IDs des PRs déjà présentées (pour ne notifier que les nouvelles).
    pub seen: BTreeSet<String>,
    /// PRs masquées, avec le SHA du dernier commit au moment du mute.
    pub muted: BTreeMap<String, MuteEntry>,
    /// Faux tant qu'aucune synchro n'a eu lieu : la première ne notifie rien.
    pub initialized: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MuteEntry {
    pub head_sha: String,
    pub reference: String,
    pub title: String,
    pub muted_at: DateTime<Utc>,
}

/// Résultat d'une synchro.
#[derive(Debug, Default)]
pub struct Update {
    /// À afficher dans la liste « À revoir ».
    pub visible: Vec<PullRequest>,
    /// Sous-ensemble de `visible` à notifier.
    pub new: Vec<PullRequest>,
    /// Masquées et toujours sur le même commit.
    pub muted: Vec<PullRequest>,
    /// Masquées qui reviennent parce qu'un nouveau commit a été poussé.
    pub unmuted_by_push: Vec<PullRequest>,
}

impl State {
    pub fn path() -> Result<PathBuf> {
        Ok(dirs::data_dir()
            .with_context(|| tr!("data directory not found", "dossier de données introuvable"))?
            .join("greener")
            .join("state.json"))
    }

    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).with_context(|| tr!("unreadable state: {}", "état illisible : {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| tr!("reading {}", "lecture de {}", path.display())),
        }
    }

    pub fn save(&self) -> Result<()> {
        write_atomic(&Self::path()?, &serde_json::to_vec_pretty(self)?)
    }

    /// Intègre le résultat d'une recherche : trie visibles / masquées, détecte
    /// les nouvelles, et oublie les PRs qui ne sont plus remontées (mergées,
    /// fermées, approuvées).
    pub fn apply(&mut self, prs: Vec<PullRequest>) -> Update {
        let mut up = Update::default();
        let first_sync = !self.initialized;

        for pr in prs {
            if let Some(m) = self.muted.get(&pr.id) {
                if m.head_sha == pr.head_sha {
                    up.muted.push(pr);
                    continue;
                }
                // Nouveau push : la PR revient et compte comme nouvelle.
                self.muted.remove(&pr.id);
                self.seen.remove(&pr.id);
                up.unmuted_by_push.push(pr.clone());
            }
            if !first_sync && !self.seen.contains(&pr.id) {
                up.new.push(pr.clone());
            }
            up.visible.push(pr);
        }

        // Les masquées comptent comme vues : démasquées à la main, elles ne sont pas renotifiées.
        let present: BTreeSet<&String> = up.visible.iter().chain(&up.muted).map(|p| &p.id).collect();
        self.muted.retain(|id, _| present.contains(id));
        self.seen = present.into_iter().cloned().collect();
        self.initialized = true;
        up
    }

    pub fn mute(&mut self, pr: &PullRequest) {
        self.muted.insert(
            pr.id.clone(),
            MuteEntry {
                head_sha: pr.head_sha.clone(),
                reference: pr.reference(),
                title: pr.title.clone(),
                muted_at: Utc::now(),
            },
        );
    }

    /// Démasque par ID de nœud ou par référence `owner/repo#n`.
    pub fn unmute(&mut self, key: &str) -> bool {
        let id = self
            .muted
            .iter()
            .find(|(id, m)| id.as_str() == key || m.reference.eq_ignore_ascii_case(key))
            .map(|(id, _)| id.clone());
        id.map(|id| self.muted.remove(&id).is_some()).unwrap_or(false)
    }
}

/// Écrit via un fichier temporaire puis renomme : jamais de fichier à moitié écrit.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().with_context(|| tr!("path without parent directory", "chemin sans dossier parent"))?;
    std::fs::create_dir_all(dir).with_context(|| tr!("creating {}", "création de {}", dir.display()))?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).with_context(|| tr!("writing {}", "écriture de {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| tr!("writing {}", "écriture de {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CiState;

    fn pr(id: &str, sha: &str) -> PullRequest {
        PullRequest {
            id: id.into(),
            repo: "o/r".into(),
            number: 1,
            title: "t".into(),
            url: "u".into(),
            author: "a".into(),
            additions: 0,
            deletions: 0,
            created_at: Utc::now(),
            head_sha: sha.into(),
            ci: CiState::None,
            is_draft: false,
            reasons: vec![],
        }
    }
    fn ids(v: &[PullRequest]) -> Vec<&str> {
        v.iter().map(|p| p.id.as_str()).collect()
    }

    #[test]
    fn first_sync_notifies_nothing_then_only_new() {
        let mut s = State::default();
        let up = s.apply(vec![pr("A", "1"), pr("B", "1")]);
        assert_eq!(ids(&up.visible), ["A", "B"]);
        assert!(up.new.is_empty());

        let up = s.apply(vec![pr("A", "1"), pr("B", "1"), pr("C", "1")]);
        assert_eq!(ids(&up.new), ["C"]);

        let up = s.apply(vec![pr("A", "2"), pr("B", "1"), pr("C", "1")]);
        assert!(up.new.is_empty(), "un push sur une PR visible ne renotifie pas");
    }

    #[test]
    fn manual_unmute_does_not_renotify() {
        let mut s = State::default();
        s.apply(vec![pr("A", "1")]);
        s.mute(&pr("A", "1"));
        s.apply(vec![pr("A", "1")]);
        assert!(s.unmute("A"));
        let up = s.apply(vec![pr("A", "1")]);
        assert_eq!(ids(&up.visible), ["A"]);
        assert!(up.new.is_empty(), "une PR démasquée à la main n'est pas nouvelle");
    }

    #[test]
    fn muted_pr_comes_back_on_push() {
        let mut s = State::default();
        s.apply(vec![pr("A", "1"), pr("B", "1")]);
        s.mute(&pr("A", "1"));

        let up = s.apply(vec![pr("A", "1"), pr("B", "1")]);
        assert_eq!(ids(&up.visible), ["B"]);
        assert_eq!(ids(&up.muted), ["A"]);
        assert!(up.new.is_empty());

        let up = s.apply(vec![pr("A", "2"), pr("B", "1")]);
        assert_eq!(ids(&up.visible), ["A", "B"]);
        assert_eq!(ids(&up.unmuted_by_push), ["A"]);
        assert_eq!(ids(&up.new), ["A"], "revient et renotifie");
        assert!(s.muted.is_empty());
    }

    #[test]
    fn forgets_closed_prs() {
        let mut s = State::default();
        s.apply(vec![pr("A", "1"), pr("B", "1")]);
        s.mute(&pr("B", "1"));
        s.apply(vec![pr("A", "1")]);
        assert!(s.muted.is_empty(), "B fermée : son mute est oublié");
        assert_eq!(s.seen.len(), 1);
        // Si elle est rouverte, elle compte comme nouvelle.
        let up = s.apply(vec![pr("A", "1"), pr("B", "1")]);
        assert_eq!(ids(&up.new), ["B"]);
    }

    #[test]
    fn unmute_by_reference() {
        let mut s = State::default();
        s.mute(&pr("A", "1"));
        assert!(!s.unmute("o/r#2"));
        assert!(s.unmute("O/R#1"));
        assert!(s.muted.is_empty());
    }
}
