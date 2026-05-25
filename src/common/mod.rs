//! `lib` — Shared primitives: types, errors, thread-safe state, seed repos.

mod types;
mod error;
mod state;
mod seeds;

pub use types::{RepoInfo, UserInfo};
pub use error::CrawlerError;
pub use state::SharedState;
pub use seeds::get_seed_repos;
