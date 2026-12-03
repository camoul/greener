//! `greener` : outil en ligne de commande pour tester le cœur sans interface.

use anyhow::Result;
use chrono::Utc;
use clap::{Parser, Subcommand};
use greener_core::config::Config;
use greener_core::github::Client;
use greener_core::model::human_age;
use greener_core::store::State;
use greener_core::{PrRef, PullRequest, Reason, auth, feed};

#[derive(Parser)]
#[command(name = "greener", about = "Approuver ou masquer les PRs GitHub qui te concernent")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Affiche le compte GitHub utilisé
    Whoami,
    /// Liste les PRs à revoir (ne modifie pas l'état)
    List {
        /// Sortie JSON
        #[arg(long)]
        json: bool,
        /// Affiche aussi les PRs masquées
        #[arg(long)]
        all: bool,
    },
    /// Synchronise et affiche uniquement les nouvelles PRs (ce que l'app notifiera)
    Poll,
    /// Approuve une PR : owner/repo#123 ou URL
    Approve {
        pr: PrRef,
        /// Affiche ce qui serait fait sans rien envoyer à GitHub
        #[arg(long)]
        dry_run: bool,
    },
    /// Masque une PR de ta liste (local, rien n'est envoyé à GitHub)
    Mute { pr: PrRef },
    /// Remet une PR masquée dans la liste
    Unmute { pr: PrRef },
    /// Gère les repos favoris
    Fav {
        #[command(subcommand)]
        cmd: FavCmd,
    },
    /// Affiche les requêtes de recherche et les chemins des fichiers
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
    if let Err(e) = run(Cli::parse()).await {
        eprintln!("erreur : {e:#}");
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
                    println!("\nMasquées");
                    up.muted.iter().for_each(print_row);
                } else if !up.muted.is_empty() {
                    println!("\n{} PR(s) masquée(s), --all pour les voir", up.muted.len());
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
                println!("Première synchro : {} PR(s) enregistrée(s), aucune notification.", up.visible.len());
            } else if up.new.is_empty() {
                println!("Rien de nouveau ({} à revoir).", up.visible.len());
            } else {
                for pr in &up.unmuted_by_push {
                    println!("(revient après un nouveau push : {})", pr.reference());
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
                println!("--dry-run : rien envoyé. Approuverait {} avec le message {:?}.", pr, cfg.approve_comment);
            } else {
                client.approve(&found.id, cfg.approve_comment.as_deref()).await?;
                println!("Approuvée : {pr}");
            }
        }

        Cmd::Mute { pr } => {
            let found = client()?.get_pr(&pr).await?;
            let mut state = State::load()?;
            state.mute(&found);
            state.save()?;
            println!("Masquée : {pr} (revient si un nouveau commit est poussé)");
        }

        Cmd::Unmute { pr } => {
            let mut state = State::load()?;
            if state.unmute(&pr.to_string()) {
                state.save()?;
                println!("Remise dans la liste : {pr}");
            } else {
                println!("{pr} n'était pas masquée.");
            }
        }

        Cmd::Fav { cmd } => {
            let mut cfg = Config::load()?;
            match cmd {
                FavCmd::List => {
                    if cfg.favorites.is_empty() {
                        println!("Aucun repo favori. Ajoute-en avec : greener fav add owner/repo");
                    }
                    cfg.favorites.iter().for_each(|r| println!("{r}"));
                }
                FavCmd::Add { repo } => {
                    if cfg.add_favorite(&repo)? {
                        cfg.save()?;
                        println!("Ajouté : {repo}");
                    } else {
                        println!("{repo} est déjà dans les favoris.");
                    }
                }
                FavCmd::Rm { repo } => {
                    if cfg.remove_favorite(&repo) {
                        cfg.save()?;
                        println!("Retiré : {repo}");
                    } else {
                        println!("{repo} n'est pas dans les favoris.");
                    }
                }
            }
        }

        Cmd::Config => {
            let cfg = Config::load()?;
            println!("config : {}", Config::path()?.display());
            println!("état   : {}", State::path()?.display());
            println!("\nRequêtes de recherche :");
            for (reason, q) in feed::search_queries(&cfg) {
                println!("  [{}] {q}", reason.label());
            }
        }
    }
    Ok(())
}

fn print_grouped(prs: &[PullRequest]) {
    if prs.is_empty() {
        println!("Rien à revoir. Tout est vert.");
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
