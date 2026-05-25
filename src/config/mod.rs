//! `config` — TOML-backed application configuration.
//! Loads and saves `app.config.toml`, exposing typed structs for every
//! configurable knob in the crawler.

mod settings;

pub use settings::AppConfig;
pub use settings::CrawlerConfig;
