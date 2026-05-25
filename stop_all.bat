@echo off
echo Stopping Git Crawler processes...

REM Force kill any running instances of git-crawler.exe
taskkill /F /IM git-crawler.exe /T >nul 2>&1

echo All Git Crawler processes have been stopped.
pause
