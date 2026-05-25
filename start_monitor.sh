#!/usr/bin/env bash
# Start the Git Crawler Monitor in release mode

echo "Starting Git Crawler Live Dashboard..."
cargo run --release -- monitor
