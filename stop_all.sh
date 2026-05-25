#!/usr/bin/env bash

echo "Stopping Git Crawler processes..."

# Kill the crawler and monitor processes if they are running
pkill -f "git-crawler crawl"
pkill -f "git-crawler monitor"

echo "All Git Crawler processes have been stopped."
