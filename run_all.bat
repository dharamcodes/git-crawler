@echo off
echo Starting Git Crawler in the background...

REM Run the crawler in a new hidden/background process
start /b cmd /c "cargo run --release -- crawl > crawler_output.log 2>&1"

echo Crawler started.
echo Crawler logs are being written to crawler_output.log
echo Data will be written to the host output directory configured in app.config.toml (default: ./data)
echo.
echo Waiting a few seconds for the crawler server to initialize...
timeout /t 3 /nobreak > nul

echo Starting Live Dashboard Monitor...
cargo run --release -- monitor

echo Monitor exited.
pause
