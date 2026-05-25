use anyhow::{anyhow, Context, Result};
use reqwest::blocking::Client;
use std::collections::HashSet;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tracing::{info, warn};

use crate::common::{RepoInfo, UserInfo};
use crate::config::CrawlerConfig;

// ─────────────────────────────────────────────────────────────
// GithubScraper
// ─────────────────────────────────────────────────────────────

/// Fetches GitHub user and repository data.
///
/// Two modes:
/// - **Authenticated** (token present): GitHub REST API — 5,000 req/hr, JSON.
/// - **Anonymous** (no token): HTML scraping fallback — no rate limit but fragile.
pub struct GithubScraper {
    client: Client,
    token: Option<String>,
    cfg: CrawlerConfig,
}

impl GithubScraper {
    pub fn new(client: Client, token: Option<String>, cfg: CrawlerConfig) -> Self {
        Self { client, token, cfg }
    }

    // ── Internal helpers ──────────────────────────────────────

    fn auth_header(&self) -> Option<String> {
        self.token.as_deref().filter(|t| !t.is_empty())
            .map(|t| format!("token {}", t))
    }

    fn base_request(&self, url: &str) -> reqwest::blocking::RequestBuilder {
        let mut req = self.client
            .get(url)
            .header("User-Agent", "git-crawler/0.1.0")
            .header("Accept", "application/vnd.github.v3+json");
        if let Some(auth) = self.auth_header() {
            req = req.header("Authorization", auth);
        }
        req
    }

    fn browser_request(&self, url: &str) -> reqwest::blocking::RequestBuilder {
        self.client.get(url).header(
            "User-Agent",
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) \
             AppleWebKit/537.36 (KHTML, like Gecko) \
             Chrome/124.0.0.0 Safari/537.36",
        )
    }

    /// Parse `X-RateLimit-Reset` header into an `Instant`.
    fn parse_rate_limit_reset(response: &reqwest::blocking::Response) -> Option<Instant> {
        let reset_str = response.headers().get("X-RateLimit-Reset")?.to_str().ok()?;
        let epoch_secs: u64 = reset_str.parse().ok()?;
        let reset_sys = UNIX_EPOCH + Duration::from_secs(epoch_secs);
        let duration = reset_sys.duration_since(SystemTime::now()).ok()?;
        Some(Instant::now() + duration)
    }

    // ── Public API ────────────────────────────────────────────

    /// Fetch the first page of stargazers for `owner/repo`.
    pub fn fetch_stargazers(&self, repo: &str) -> Result<Vec<UserInfo>> {
        if self.auth_header().is_some() {
            let url = format!("{}/repos/{}/stargazers", self.cfg.github_api_base_url, repo);
            let resp = self.base_request(&url)
                .query(&[("per_page", self.cfg.api_per_page_users.to_string())])
                .send()
                .context("Failed to fetch stargazers")?;

            let status = resp.status().as_u16();
            if resp.status().is_success() {
                return Ok(resp.json::<Vec<UserInfo>>().unwrap_or_default());
            }
            if status == 403 || status == 429 {
                warn!("Stargazers fetch rate-limited ({})", status);
                return Ok(vec![]);
            }
        }

        // HTML fallback
        info!("Fetching stargazers via HTML for {}", repo);
        let url = format!("{}/{}/stargazers", self.cfg.github_html_base_url, repo);
        let resp = self.browser_request(&url).send()?;
        if resp.status().is_success() {
            let html = resp.text().unwrap_or_default();
            return Ok(scrape_usernames(&html)
                .into_iter()
                .map(|u| UserInfo { login: u, id: 0 })
                .collect());
        }
        Ok(vec![])
    }

    /// Fetch the first page of subscribers/watchers for `owner/repo`.
    pub fn fetch_subscribers(&self, repo: &str) -> Result<Vec<UserInfo>> {
        if self.auth_header().is_some() {
            let url = format!("{}/repos/{}/subscribers", self.cfg.github_api_base_url, repo);
            let resp = self.base_request(&url)
                .query(&[("per_page", self.cfg.api_per_page_users.to_string())])
                .send()
                .context("Failed to fetch subscribers")?;

            let status = resp.status().as_u16();
            if resp.status().is_success() {
                return Ok(resp.json::<Vec<UserInfo>>().unwrap_or_default());
            }
            if status == 403 || status == 429 {
                warn!("Subscribers fetch rate-limited ({})", status);
                return Ok(vec![]);
            }
        }

        // HTML fallback
        info!("Fetching watchers via HTML for {}", repo);
        let url = format!("{}/{}/watchers", self.cfg.github_html_base_url, repo);
        let resp = self.browser_request(&url).send()?;
        if resp.status().is_success() {
            let html = resp.text().unwrap_or_default();
            return Ok(scrape_usernames(&html)
                .into_iter()
                .map(|u| UserInfo { login: u, id: 0 })
                .collect());
        }
        Ok(vec![])
    }

    /// Fetch followers of `username`.
    ///
    /// Returns `(users, rate_limit_reset_instant)`.
    /// `reset_instant` is `Some` when the API signalled a rate-limit hit.
    pub fn fetch_user_followers(
        &self,
        username: &str,
    ) -> Result<(Vec<UserInfo>, Option<Instant>)> {
        if self.auth_header().is_some() {
            let url = format!("{}/users/{}/followers", self.cfg.github_api_base_url, username);
            let resp = self.base_request(&url)
                .query(&[("per_page", self.cfg.api_per_page_users.to_string())])
                .send()
                .context("Failed to fetch followers")?;

            let reset = Self::parse_rate_limit_reset(&resp);
            let status = resp.status().as_u16();

            if resp.status().is_success() {
                return Ok((resp.json::<Vec<UserInfo>>().unwrap_or_default(), None));
            }
            if status == 403 || status == 429 {
                let until = reset.unwrap_or_else(|| Instant::now() + Duration::from_secs(60));
                return Ok((vec![], Some(until)));
            }
            return Err(anyhow!("Followers API returned {}", status));
        }

        // HTML fallback
        let url = format!("{}/{}?tab=followers", self.cfg.github_html_base_url, username);
        let resp = self.browser_request(&url).send()?;
        if resp.status().is_success() {
            let html = resp.text().unwrap_or_default();
            let users = scrape_usernames(&html)
                .into_iter()
                .map(|u| UserInfo { login: u, id: 0 })
                .collect();
            return Ok((users, None));
        }
        Ok((vec![], Some(Instant::now() + Duration::from_secs(10))))
    }

    /// Fetch public repositories of `username`.
    ///
    /// Returns `(repos, rate_limit_reset_instant)`.
    pub fn fetch_user_repos(
        &self,
        username: &str,
    ) -> Result<(Vec<RepoInfo>, Option<Instant>)> {
        if self.auth_header().is_some() {
            let url = format!("{}/users/{}/repos", self.cfg.github_api_base_url, username);
            let resp = self.base_request(&url)
                .query(&[
                    ("per_page", self.cfg.api_per_page_repos.to_string()), 
                    ("sort", "updated".to_string())
                ])
                .send()
                .context("Failed to fetch user repos")?;

            let reset = Self::parse_rate_limit_reset(&resp);
            let status = resp.status().as_u16();

            if resp.status().is_success() {
                return Ok((resp.json::<Vec<RepoInfo>>().unwrap_or_default(), None));
            }
            if status == 403 || status == 429 {
                let until = reset.unwrap_or_else(|| Instant::now() + Duration::from_secs(60));
                return Ok((vec![], Some(until)));
            }
            return Err(anyhow!("Repos API returned {}", status));
        }

        // HTML fallback
        let url = format!("{}/{}?tab=repositories", self.cfg.github_html_base_url, username);
        let resp = self.browser_request(&url).send()?;
        if resp.status().is_success() {
            let html = resp.text().unwrap_or_default();
            return Ok((scrape_repos(username, &html, &self.cfg.github_html_base_url), None));
        }
        Ok((vec![], Some(Instant::now() + Duration::from_secs(10))))
    }
}

// ─────────────────────────────────────────────────────────────
// HTML parsing helpers
// ─────────────────────────────────────────────────────────────

/// Extract GitHub usernames from page HTML using hovercard anchors.
fn scrape_usernames(html: &str) -> Vec<String> {
    let mut users = HashSet::new();
    let pattern = "data-hovercard-url=\"/users/";
    let mut cursor = 0;
    while let Some(pos) = html[cursor..].find(pattern) {
        let start = cursor + pos + pattern.len();
        if let Some(end) = html[start..].find("/hovercard") {
            let username = &html[start..start + end];
            if !username.contains('/') && !username.is_empty() {
                users.insert(username.to_string());
            }
            cursor = start + end + "/hovercard".len();
        } else {
            break;
        }
    }
    users.into_iter().collect()
}

/// Extract repository listings from a GitHub user profile page.
fn scrape_repos(username: &str, html: &str, base_url: &str) -> Vec<RepoInfo> {
    let mut repos = Vec::new();
    let pattern = "itemprop=\"name codeRepository\"";
    let mut cursor = 0;

    while let Some(pos) = html[cursor..].find(pattern) {
        let match_idx = cursor + pos;
        let search_start = if match_idx > 200 { match_idx - 200 } else { 0 };
        let snippet = &html[search_start..match_idx];
        let href_pat = format!("href=\"/{}/", username);

        if let Some(hp) = snippet.rfind(&href_pat) {
            let start = hp + href_pat.len();
            if let Some(end) = snippet[start..].find('"') {
                let reponame = &snippet[start..start + end];
                if !reponame.contains('/') && !reponame.is_empty() {
                    let full_name = format!("{}/{}", username, reponame);

                    // Try to extract language from the following HTML block
                    let next_pat = html[match_idx + pattern.len()..].find(pattern);
                    let limit = match next_pat {
                        Some(p) => match_idx + pattern.len() + p,
                        None => html.len(),
                    };
                    let sub = &html[match_idx..limit];
                    let lang_pat = "itemprop=\"programmingLanguage\">";
                    let language = sub.find(lang_pat).and_then(|lp| {
                        let s = lp + lang_pat.len();
                        sub[s..].find('<').map(|ep| sub[s..s + ep].trim().to_string())
                    }).filter(|l| !l.is_empty());

                    repos.push(RepoInfo {
                        name: reponame.to_string(),
                        full_name: full_name.clone(),
                        html_url: format!("{}/{}", base_url, full_name),
                        clone_url: format!("{}/{}.git", base_url, full_name),
                        language,
                        stargazers_count: 0,
                        size: None,
                    });
                }
            }
        }
        cursor = match_idx + pattern.len();
    }
    repos
}
