use crate::config::Config;
use crate::github::Client;
use crate::model::{PullRequest, Reason};
use anyhow::Result;
use std::collections::HashMap;

/// GitHub limite une requête de recherche à 256 caractères.
const MAX_QUERY_LEN: usize = 256;

/// Construit les requêtes de recherche à lancer, une ou plusieurs par source.
pub fn search_queries(cfg: &Config) -> Vec<(Reason, String)> {
    let mut base = String::from("is:pr is:open archived:false");
    if cfg.filters.skip_drafts {
        base.push_str(" draft:false");
    }
    if cfg.filters.skip_own {
        base.push_str(" -author:@me");
    }
    if cfg.filters.skip_already_reviewed {
        base.push_str(" -reviewed-by:@me");
    }
    for a in &cfg.filters.skip_authors {
        base.push_str(&format!(" -author:{a}"));
    }

    let mut out = Vec::new();
    if cfg.sources.review_requested {
        out.push((Reason::ReviewRequested, format!("{base} review-requested:@me")));
    }
    if cfg.sources.mentions {
        out.push((Reason::Mentioned, format!("{base} mentions:@me")));
    }
    if cfg.sources.favorites {
        // Plusieurs `repo:` dans une requête = OU. On découpe pour tenir sous la limite.
        let mut current = base.clone();
        let mut has_repo = false;
        for repo in &cfg.favorites {
            let term = format!(" repo:{repo}");
            if has_repo && current.len() + term.len() > MAX_QUERY_LEN {
                out.push((Reason::Favorite, std::mem::replace(&mut current, base.clone())));
            }
            current.push_str(&term);
            has_repo = true;
        }
        if has_repo {
            out.push((Reason::Favorite, current));
        }
    }
    out
}

/// Fusionne les résultats des différentes sources : une PR trouvée par deux
/// sources n'apparaît qu'une fois, avec ses deux raisons.
pub fn merge(results: Vec<(Reason, Vec<PullRequest>)>) -> Vec<PullRequest> {
    let mut by_id: HashMap<String, PullRequest> = HashMap::new();
    for (reason, prs) in results {
        for pr in prs {
            let entry = by_id.entry(pr.id.clone()).or_insert(pr);
            if !entry.reasons.contains(&reason) {
                entry.reasons.push(reason);
                entry.reasons.sort();
            }
        }
    }
    let mut all: Vec<_> = by_id.into_values().collect();
    // Groupé par raison principale, puis du plus récent au plus ancien.
    all.sort_by(|a, b| {
        a.primary_reason()
            .cmp(&b.primary_reason())
            .then(b.created_at.cmp(&a.created_at))
    });
    all
}

/// Lance toutes les recherches en parallèle et renvoie la liste fusionnée.
pub async fn fetch(client: &Client, cfg: &Config) -> Result<Vec<PullRequest>> {
    let queries = search_queries(cfg);
    let futures = queries.iter().map(|(reason, q)| async move {
        client.search_prs(q).await.map(|prs| (*reason, prs))
    });
    let results = futures_util::future::try_join_all(futures).await?;
    Ok(merge(results))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CiState;
    use chrono::{TimeZone, Utc};

    fn pr(id: &str, hour: u32) -> PullRequest {
        PullRequest {
            id: id.into(),
            repo: "o/r".into(),
            number: 1,
            title: "t".into(),
            url: "u".into(),
            author: "a".into(),
            additions: 0,
            deletions: 0,
            created_at: Utc.with_ymd_and_hms(2026, 12, 3, hour, 0, 0).unwrap(),
            head_sha: "sha".into(),
            ci: CiState::None,
            is_draft: false,
            reasons: vec![],
        }
    }

    #[test]
    fn default_queries() {
        let q = search_queries(&Config::default());
        assert_eq!(q.len(), 2, "pas de requête favoris sans favori");
        assert_eq!(
            q[0].1,
            "is:pr is:open archived:false draft:false -author:@me -reviewed-by:@me review-requested:@me"
        );
        assert!(q[1].1.ends_with("mentions:@me"));
    }

    #[test]
    fn favorites_are_chunked_under_limit() {
        let cfg = Config {
            favorites: (0..30).map(|i| format!("botify/some-long-repository-name-{i}")).collect(),
            ..Config::default()
        };
        let fav: Vec<_> = search_queries(&cfg).into_iter().filter(|(r, _)| *r == Reason::Favorite).collect();
        assert!(fav.len() > 1);
        assert!(fav.iter().all(|(_, q)| q.len() <= MAX_QUERY_LEN));
        let total: usize = fav.iter().map(|(_, q)| q.matches(" repo:").count()).sum();
        assert_eq!(total, 30);
    }

    #[test]
    fn merge_dedups_and_sorts() {
        let merged = merge(vec![
            (Reason::Favorite, vec![pr("A", 8), pr("B", 9)]),
            (Reason::Mentioned, vec![pr("C", 7)]),
            (Reason::ReviewRequested, vec![pr("B", 9)]),
        ]);
        let ids: Vec<_> = merged.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["B", "C", "A"]);
        assert_eq!(merged[0].reasons, [Reason::ReviewRequested, Reason::Favorite]);
    }
}
