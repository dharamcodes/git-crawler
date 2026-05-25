#!/usr/bin/env bash

echo "Starting Git Crawler in the background..."
# Run the crawler in detached mode
cargo run --release -- crawl > crawler_output.log 2>&1 &
CRAWLER_PID=$!

echo "Crawler started with PID $CRAWLER_PID"
echo "Crawler logs are being written to crawler_output.log"
echo "Data will be written to the host output directory configured in app.config.toml (default: ./data)"
echo ""
echo "Waiting a few seconds for the crawler server to initialize..."
sleep 3

echo "Starting Live Dashboard Monitor..."
cargo run --release -- monitor

echo "Monitor exited. Stopping crawler..."
kill $CRAWLER_PID 2>/dev/null
