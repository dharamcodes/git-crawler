/// Typed domain errors for the git-crawler.
///
/// Use `CrawlerError` for recoverable, expected failure modes (API errors,
/// size limits, config mistakes). Wrap it in `anyhow::Error` for propagation.
#[derive(thiserror::Error, Debug)]
#[allow(dead_code)]
pub enum CrawlerError {
    /// GitHub REST API returned a non-success HTTP status.
    #[error("GitHub API error {status}: {body}")]
    Api { status: u16, body: String },

    /// `git clone` exited with a non-zero status.
    #[error("Clone failed for '{repo}': {reason}")]
    Clone { repo: String, reason: String },

    /// A configuration value failed validation.
    #[error("Config error: {0}")]
    Config(String),

    /// A standard I/O operation failed.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// JSON de/serialization failed.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// TOML de/serialization failed.
    #[error("TOML parse error: {0}")]
    Toml(String),
}

impl From<toml::de::Error> for CrawlerError {
    fn from(e: toml::de::Error) -> Self {
        CrawlerError::Toml(e.to_string())
    }
}
