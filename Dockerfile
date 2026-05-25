# ─── Builder Stage ──────────────────────────────────────────────────────────
FROM rust:slim-bookworm AS builder

# Install build dependencies
RUN apt-get update && apt-get install -y \
    pkg-config \
    libssl-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Copy the Cargo files
COPY Cargo.toml ./

# Create a dummy src/main.rs to build dependencies first (caching)
RUN mkdir src && \
    echo "fn main() {}" > src/main.rs && \
    cargo build --release && \
    rm -rf src

# Now copy the actual source code
COPY src ./src

# Build the real application
RUN touch src/main.rs && cargo build --release

# ─── Runtime Stage ──────────────────────────────────────────────────────────
FROM debian:bookworm-slim

# Install git (required for cloning) and ca-certificates (for HTTPS)
RUN apt-get update && apt-get install -y \
    git \
    ca-certificates \
    libssl-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Copy the built binary
COPY --from=builder /app/target/release/git-crawler /usr/local/bin/git-crawler

# Create directories for data and temp clones
RUN mkdir -p /app/data /app/temp_clones

# Set environment variables for the crawler configuration
ENV GIT_CRAWLER_CONFIG=/app/app.config.toml

# Expose the monitor server port
EXPOSE 8080

ENTRYPOINT ["git-crawler"]
CMD ["crawl"]
