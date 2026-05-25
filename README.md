# Git Crawler

A high-performance, multi-threaded GitHub social-graph crawler and code extractor built in Rust.

`git-crawler` discovers repositories by walking the GitHub social graph (stargazers and watchers of seed repositories, and their followers), securely shallow-clones repositories in parallel, extracts source code files based on specified programming languages, and monitors its own resource usage.

## Features

- **Multi-threaded Architecture**: Spawns multiple concurrent worker threads for fetching API metadata and cloning repositories efficiently.
- **Configurable Extraction**: Filter extractions by programming language, maximum file size, repository size, and total allowed data output size.
- **Docker Ready**: Includes a multi-stage Dockerfile and a `docker-compose.yml` for seamless, containerized background execution with volume mapping for large datasets (up to 1TB+).
- **Live CLI Dashboard**: Real-time terminal dashboard to monitor thread states, file counts, and disk/memory utilization.
- **Smart Rate Limiting**: Automatically respects GitHub API rate limits, sleeping threads individually when `X-RateLimit-Reset` triggers.
- **HTML Fallback**: Capable of falling back to anonymous HTML scraping if a GitHub API token is exhausted or unprovided.

## Quick Start (Docker)

The recommended way to run `git-crawler` is via Docker Compose to easily handle volume mapping and background execution.

```bash
# 1. Edit the configuration file (optional but recommended to add your GitHub token)
nano app.config.toml

# 2. Build and start the crawler in the background
docker-compose up --build -d

# 3. View the live CLI monitor dashboard
cargo run --release -- monitor
```

## Quick Start (Local/Cargo)

Ensure you have [Rust](https://www.rust-lang.org/tools/install) installed.

```bash
# Generate the default configuration file
cargo run --release -- init-config

# Run the crawler
cargo run --release -- crawl --config app.config.toml
```

## Configuration

All configuration is driven by `app.config.toml`. See the generated file for heavily commented details on setting file sizes, target languages, data limits, and GitHub tokens.

## License

This project is licensed under the MIT License - see the [LICENSE](LICENSE) file for details.
