//! `greener` : outil en ligne de commande pour tester le cœur sans interface.
//! Les messages suivent la langue choisie dans l'app ; l'aide (`--help`) est en anglais.

use anyhow::Result;
use chrono::Utc;
use clap::{Parser, Subcommand};
use greener_core::config::Config;
use greener_core::github::Client;
use greener_core::model::human_age;
use greener_core::store::State;
use greener_core::{PrRef, PullRequest, Reason, auth, feed, i18n, tr};

#[derive(Parser)]
#[command(name = "greener", about = "Approve or mute the GitHub PRs that concern you")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show the GitHub account in use
    Whoami,
    /// List PRs to review (does not change state)
    List {
        /// JSON output
        #[arg(long)]
        json: bool,
        /// Also show muted PRs
        #[arg(long)]
        all: bool,
    },
    /// Sync and show only new PRs (what the app would notify)
    Poll,
    /// Approve a PR: owner/repo#123 or URL
    Approve {
        pr: PrRef,
        /// Show what would happen without sending anything to GitHub
        #[arg(long)]
        dry_run: bool,
    },
    /// Hide a PR from your list (local only, nothing sent to GitHub)
    Mute { pr: PrRef },
    /// Put a muted PR back in the list
    Unmute { pr: PrRef },
    /// Manage favorite repos
    Fav {
        #[command(subcommand)]
        cmd: FavCmd,
    },
    /// Show search queries and file paths
    Config,
}

#[derive(Subcommand)]
enum FavCmd {
    List,
    Add { repo: String },
    Rm { repo: String },
}

#[tokio::main]
async fn main() {
    // Langue des messages : celle choisie dans l'app (anglais par défaut).
    if let Ok(cfg) = Config::load() {
        i18n::set_lang(cfg.language);
    }
    if let Err(e) = run(Cli::parse()).await {
        eprintln!("{} {e:#}", i18n::pick("error:", "erreur :"));
        std::process::exit(1);
    }
}

fn client() -> Result<Client> {
    Client::new(auth::resolve_token()?)
}

async fn run(cli: Cli) -> Result<()> {
    match cli.cmd {
        Cmd::Whoami => println!("{}", client()?.viewer_login().await?),

        Cmd::List { json, all } => {
            let cfg = Config::load()?;
            let prs = feed::fetch(&client()?, &cfg).await?;
            // Copie de l'état : `list` ne consomme pas les « nouvelles ».
            let mut state = State::load()?;
            let up = state.apply(prs);
            if json {
                println!("{}", serde_json::to_string_pretty(&up.visible)?);
            } else {
                print_grouped(&up.visible);
                if all && !up.muted.is_empty() {
                    println!("\n{}", i18n::pick("Muted", "Masquées"));
                    up.muted.iter().for_each(print_row);
                } else if !up.muted.is_empty() {
                    let n = up.muted.len();
                    println!("\n{}", tr!("{n} muted PR(s), --all to show them", "{n} PR(s) masquée(s), --all pour les voir"));
                }
            }
        }

        Cmd::Poll => {
            let cfg = Config::load()?;
            let prs = feed::fetch(&client()?, &cfg).await?;
            let mut state = State::load()?;
            let first = !state.initialized;
            let up = state.apply(prs);
            state.save()?;
            if first {
                let n = up.visible.len();
                println!("{}", tr!("First sync: {n} PR(s) recorded, no notification.", "Première synchro : {n} PR(s) enregistrée(s), aucune notification."));
            } else if up.new.is_empty() {
                let n = up.visible.len();
                println!("{}", tr!("Nothing new ({n} to review).", "Rien de nouveau ({n} à revoir)."));
            } else {
                for pr in &up.unmuted_by_push {
                    println!("{}", tr!("(back after a new push: {})", "(revient après un nouveau push : {})", pr.reference()));
                }
                up.new.iter().for_each(print_row);
            }
        }

        Cmd::Approve { pr, dry_run } => {
            let cfg = Config::load()?;
            let client = client()?;
            let found = client.get_pr(&pr).await?;
            print_row(&found);
            if dry_run {
                println!("{}", tr!(
                    "--dry-run: nothing sent. Would approve {} with message {:?}.",
                    "--dry-run : rien envoyé. Approuverait {} avec le message {:?}.",
                    pr, cfg.approve_comment
                ));
            } else {
                client.approve(&found.id, cfg.approve_comment.as_deref()).await?;
                println!("{}", tr!("Approved: {pr}", "Approuvée : {pr}"));
            }
        }

        Cmd::Mute { pr } => {
            let found = client()?.get_pr(&pr).await?;
            let mut state = State::load()?;
            state.mute(&found);
            state.save()?;
            println!("{}", tr!("Muted: {pr} (comes back if a new commit is pushed)", "Masquée : {pr} (revient si un nouveau commit est poussé)"));
        }

        Cmd::Unmute { pr } => {
            let mut state = State::load()?;
            if state.unmute(&pr.to_string()) {
                state.save()?;
                println!("{}", tr!("Back in the list: {pr}", "Remise dans la liste : {pr}"));
            } else {
                println!("{}", tr!("{pr} was not muted.", "{pr} n'était pas masquée."));
            }
        }

        Cmd::Fav { cmd } => {
            let mut cfg = Config::load()?;
            match cmd {
                FavCmd::List => {
                    if cfg.favorites.is_empty() {
                        println!("{}", tr!("No favorite repos. Add one with: greener fav add owner/repo", "Aucun repo favori. Ajoute-en avec : greener fav add owner/repo"));
                    }
                    cfg.favorites.iter().for_each(|r| println!("{r}"));
                }
                FavCmd::Add { repo } => {
                    if cfg.add_favorite(&repo)? {
                        cfg.save()?;
                        println!("{}", tr!("Added: {repo}", "Ajouté : {repo}"));
                    } else {
                        println!("{}", tr!("{repo} is already a favorite.", "{repo} est déjà dans les favoris."));
                    }
                }
                FavCmd::Rm { repo } => {
                    if cfg.remove_favorite(&repo) {
                        cfg.save()?;
                        println!("{}", tr!("Removed: {repo}", "Retiré : {repo}"));
                    } else {
                        println!("{}", tr!("{repo} is not a favorite.", "{repo} n'est pas dans les favoris."));
                    }
                }
            }
        }

        Cmd::Config => {
            let cfg = Config::load()?;
            println!("config: {}", Config::path()?.display());
            println!("state:  {}", State::path()?.display());
            println!("{}", tr!("language: {:?}", "langue : {:?}", cfg.language));
            println!("\n{}", i18n::pick("Search queries:", "Requêtes de recherche :"));
            for (reason, q) in feed::search_queries(&cfg) {
                println!("  [{}] {q}", reason.label());
            }
        }
    }
    Ok(())
}

fn print_grouped(prs: &[PullRequest]) {
    if prs.is_empty() {
        println!("{}", i18n::pick("Nothing to review. All green.", "Rien à revoir. Tout est vert."));
        return;
    }
    let mut current: Option<Reason> = None;
    for pr in prs {
        let r = pr.primary_reason();
        if current != Some(r) {
            if current.is_some() {
                println!();
            }
            println!("{}", r.label());
            current = Some(r);
        }
        print_row(pr);
    }
}

fn print_row(pr: &PullRequest) {
    println!(
        "  {:<32} {}\n  {:<32} @{} · +{} −{} · CI {} · {}",
        pr.reference(),
        pr.title,
        "",
        pr.author,
        pr.additions,
        pr.deletions,
        pr.ci.symbol(),
        human_age(pr.created_at, Utc::now()),
    );
}
