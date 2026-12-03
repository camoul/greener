//! Cœur de Greener : tout ce qui ne dépend pas de l'interface.
//!
//! - [`auth`]   : récupération du token GitHub (`gh auth token` ou variable d'env)
//! - [`config`] : réglages utilisateur (sources, repos favoris, filtres)
//! - [`github`] : client GraphQL (recherche, approve)
//! - [`feed`]   : construction des requêtes de recherche et fusion des sources
//! - [`store`]  : état local (PRs déjà vues, PRs masquées)
//! - [`i18n`]   : langue de l'interface (anglais, français)

pub mod auth;
pub mod config;
pub mod feed;
pub mod github;
pub mod i18n;
pub mod model;
pub mod store;

pub use i18n::Lang;
pub use model::{CiState, PrRef, PullRequest, Reason};
