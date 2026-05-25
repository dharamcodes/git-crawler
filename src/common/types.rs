use serde::{Deserialize, Serialize};

// ─────────────────────────────────────────────────────────────
// Core data types shared across all modules
// ─────────────────────────────────────────────────────────────

/// Repository information returned by the GitHub API or scraped from HTML.
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct RepoInfo {
    /// Short repository name (e.g. `"spring-boot"`).
    pub name: String,

    /// Full `owner/repo` identifier (e.g. `"spring-projects/spring-boot"`).
    pub full_name: String,

    /// GitHub web URL (e.g. `"https://github.com/spring-projects/spring-boot"`).
    pub html_url: String,

    /// Git clone URL (e.g. `"https://github.com/spring-projects/spring-boot.git"`).
    pub clone_url: String,

    /// Primary programming language as reported by GitHub (may be `None`).
    pub language: Option<String>,

    /// Number of stars at time of discovery.
    pub stargazers_count: u32,

    /// Repository size in KB as reported by GitHub API metadata (may be `None`
    /// when data comes from HTML scraping).
    pub size: Option<u64>,
}

/// Minimal GitHub user record — only the fields we need for graph traversal.
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct UserInfo {
    /// GitHub username / login handle.
    pub login: String,

    /// GitHub numeric user ID (0 when obtained via HTML scraping).
    pub id: u64,
}
