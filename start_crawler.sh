#!/usr/bin/env bash
# Start the Git Crawler in release mode

echo "Building and starting Git Crawler..."
cargo run --release -- crawl
