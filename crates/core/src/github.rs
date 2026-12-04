use crate::model::{CiState, PrRef, PullRequest};
use crate::tr;
use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

const ENDPOINT: &str = "https://api.github.com/graphql";

const PR_FIELDS: &str = r#"
fragment Pr on PullRequest {
  id number title url isDraft additions deletions createdAt headRefOid
  author { login }
  repository { nameWithOwner }
  commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
}"#;

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    token: String,
}

impl Client {
    pub fn new(token: impl Into<String>) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("greener/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(30))
            .build()?;
        Ok(Client { http, token: token.into() })
    }

    /// Lectures : réessaie sur les erreurs temporaires (5xx, timeout, réponse vide).
    async fn query<T: DeserializeOwned>(&self, query: &str, variables: Value) -> Result<T> {
        const BACKOFF: [u64; 2] = [1, 3];
        let mut attempt = 0;
        loop {
            match self.send(query, &variables).await {
                Err(Failure::Transient(e)) if attempt < BACKOFF.len() => {
                    eprintln!("[greener] GitHub, erreur temporaire, nouvel essai : {e:#}");
                    tokio::time::sleep(std::time::Duration::from_secs(BACKOFF[attempt])).await;
                    attempt += 1;
                }
                Err(Failure::Transient(e) | Failure::Fatal(e)) => return Err(e),
                Ok(body) => return Self::data(body),
            }
        }
    }

    /// Écritures : un seul essai, pour ne jamais envoyer une approbation deux fois.
    async fn mutate<T: DeserializeOwned>(&self, query: &str, variables: Value) -> Result<T> {
        match self.send(query, &variables).await {
            Ok(body) => Self::data(body),
            Err(Failure::Transient(e) | Failure::Fatal(e)) => Err(e),
        }
    }

    async fn send(&self, query: &str, variables: &Value) -> std::result::Result<Value, Failure> {
        let resp = self
            .http
            .post(ENDPOINT)
            .bearer_auth(&self.token)
            .json(&json!({ "query": query, "variables": variables }))
            .send()
            .await
            .map_err(|e| Failure::Transient(anyhow!(e).context(tr!("GitHub unreachable", "GitHub injoignable"))))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| Failure::Transient(anyhow!(e).context(tr!("GitHub response interrupted", "réponse GitHub interrompue"))))?;
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(Failure::Fatal(anyhow!(Unauthorized)));
        }
        if status.is_server_error() {
            return Err(Failure::Transient(anyhow!(tr!("GitHub unavailable ({status})", "GitHub indisponible ({status})"))));
        }
        let body: Value = serde_json::from_str(&text).map_err(|_| {
            let snippet: String = text.chars().take(120).collect();
            let e = anyhow!(tr!(
                "unexpected GitHub response ({status}): {:?}",
                "réponse GitHub inattendue ({status}) : {:?}",
                snippet.trim()
            ));
            if text.trim().is_empty() { Failure::Transient(e) } else { Failure::Fatal(e) }
        })?;
        if !status.is_success() {
            let msg = body["message"].as_str().unwrap_or("?");
            return Err(Failure::Fatal(anyhow!(tr!("GitHub replied {status}: {msg}", "GitHub a répondu {status} : {msg}"))));
        }
        Ok(body)
    }

    fn data<T: DeserializeOwned>(body: Value) -> Result<T> {
        if let Some(errors) = body["errors"].as_array().filter(|e| !e.is_empty()) {
            let msgs: Vec<&str> = errors.iter().filter_map(|e| e["message"].as_str()).collect();
            bail!(tr!("GitHub error: {}", "erreur GitHub : {}", msgs.join("; ")));
        }
        serde_json::from_value(body["data"].clone()).context(tr!("unexpected GitHub response", "réponse GitHub inattendue"))
    }

    pub async fn viewer_login(&self) -> Result<String> {
        let data: Value = self.query("query { viewer { login } }", json!({})).await?;
        data["viewer"]["login"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| anyhow!(tr!("login not found", "login introuvable")))
    }

    /// Recherche de PRs (jusqu'à 50 résultats, les plus récemment mises à jour). Les raisons sont ajoutées par l'appelant.
    pub async fn search_prs(&self, q: &str) -> Result<Vec<PullRequest>> {
        let query = format!(
            "query($q: String!) {{ search(query: $q, type: ISSUE, first: 50) {{ nodes {{ ...Pr }} }} }} {PR_FIELDS}"
        );
        let data: Value = self.query(&query, json!({ "q": q })).await?;
        let nodes = data["search"]["nodes"].as_array().cloned().unwrap_or_default();
        nodes
            .into_iter()
            .filter(|n| n.get("id").is_some()) // ignore d'éventuelles issues
            .map(|n| Ok(serde_json::from_value::<RawPr>(n)?.into()))
            .collect()
    }

    pub async fn get_pr(&self, r: &PrRef) -> Result<PullRequest> {
        let query = format!(
            "query($owner: String!, $name: String!, $number: Int!) {{
               repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ ...Pr }} }}
             }} {PR_FIELDS}"
        );
        let data: Value = self
            .query(&query, json!({ "owner": r.owner, "name": r.name, "number": r.number }))
            .await?;
        let node = &data["repository"]["pullRequest"];
        if node.is_null() {
            bail!(tr!("PR not found: {r}", "PR introuvable : {r}"));
        }
        Ok(serde_json::from_value::<RawPr>(node.clone())?.into())
    }

    /// Vérifie qu'un repo existe et est visible avec ce token. Renvoie son nom exact.
    pub async fn repo_name(&self, owner: &str, name: &str) -> Result<Option<String>> {
        let data: Value = self
            .query(
                "query($owner: String!, $name: String!) { repository(owner: $owner, name: $name) { nameWithOwner } }",
                json!({ "owner": owner, "name": name }),
            )
            .await
            .or_else(|e| {
                // GitHub signale un repo introuvable par une erreur GraphQL.
                if format!("{e:#}").contains("Could not resolve to a Repository") {
                    Ok(json!({ "repository": null }))
                } else {
                    Err(e)
                }
            })?;
        Ok(data["repository"]["nameWithOwner"].as_str().map(str::to_string))
    }

    /// Approuve la PR. Irréversible côté GitHub (seul un admin peut « dismiss »).
    pub async fn approve(&self, pr_id: &str, body: Option<&str>) -> Result<()> {
        let query = r#"
            mutation($id: ID!, $body: String) {
              addPullRequestReview(input: { pullRequestId: $id, event: APPROVE, body: $body }) {
                pullRequestReview { state }
              }
            }"#;
        let data: Value = self.mutate(query, json!({ "id": pr_id, "body": body })).await?;
        match data["addPullRequestReview"]["pullRequestReview"]["state"].as_str() {
            Some("APPROVED") => Ok(()),
            other => bail!(tr!(
                "approval not confirmed by GitHub (state: {other:?})",
                "approbation non confirmée par GitHub (état : {other:?})"
            )),
        }
    }
}

/// Token refusé par GitHub (401) : il faut le relire, l'utilisateur s'étant
/// peut-être reconnecté entre-temps. Repérable avec [`is_unauthorized`].
#[derive(Debug)]
pub struct Unauthorized;

impl std::fmt::Display for Unauthorized {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&tr!(
            "GitHub token rejected (401). Run `gh auth refresh`.",
            "token GitHub refusé (401). Lance `gh auth refresh`."
        ))
    }
}

impl std::error::Error for Unauthorized {}

pub fn is_unauthorized(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.is::<Unauthorized>())
}

enum Failure {
    /// Peut réussir au prochain essai (5xx, réseau, réponse vide).
    Transient(anyhow::Error),
    Fatal(anyhow::Error),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPr {
    id: String,
    number: u64,
    title: String,
    url: String,
    is_draft: bool,
    additions: u64,
    deletions: u64,
    created_at: DateTime<Utc>,
    head_ref_oid: String,
    author: Option<Login>,
    repository: Repo,
    commits: Commits,
}
#[derive(Deserialize)]
struct Login {
    login: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repo {
    name_with_owner: String,
}
#[derive(Deserialize)]
struct Commits {
    nodes: Vec<CommitNode>,
}
#[derive(Deserialize)]
struct CommitNode {
    commit: Commit,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Commit {
    status_check_rollup: Option<Rollup>,
}
#[derive(Deserialize)]
struct Rollup {
    state: String,
}

impl From<RawPr> for PullRequest {
    fn from(r: RawPr) -> Self {
        let rollup = r
            .commits
            .nodes
            .last()
            .and_then(|n| n.commit.status_check_rollup.as_ref())
            .map(|s| s.state.as_str());
        PullRequest {
            id: r.id,
            repo: r.repository.name_with_owner,
            number: r.number,
            title: r.title,
            url: r.url,
            author: r.author.map(|a| a.login).unwrap_or_else(|| "ghost".into()),
            additions: r.additions,
            deletions: r.deletions,
            created_at: r.created_at,
            head_sha: r.head_ref_oid,
            ci: CiState::from_rollup(rollup),
            is_draft: r.is_draft,
            reasons: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_raw_pr() {
        let raw: RawPr = serde_json::from_value(json!({
            "id": "PR_kw1", "number": 1842, "title": "Bump timeout", "url": "https://github.com/botify/crawler/pull/1842",
            "isDraft": false, "additions": 12, "deletions": 4, "createdAt": "2026-12-03T09:00:00Z",
            "headRefOid": "abc123", "author": null, "repository": { "nameWithOwner": "botify/crawler" },
            "commits": { "nodes": [ { "commit": { "statusCheckRollup": { "state": "FAILURE" } } } ] }
        }))
        .unwrap();
        let pr: PullRequest = raw.into();
        assert_eq!(pr.reference(), "botify/crawler#1842");
        assert_eq!(pr.author, "ghost");
        assert_eq!(pr.ci, CiState::Failure);
    }
}
