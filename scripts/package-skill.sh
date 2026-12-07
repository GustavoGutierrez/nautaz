#!/usr/bin/env bash
# Package the distributable agent skill as skills/nautaz-browser.zip (for clients that upload
# skills as a file). skills.sh installs from the directory itself; regenerate the zip whenever
# anything in skills/nautaz-browser/ changes. Deterministic: sorted entries, fixed timestamps.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root/skills"
rm -f nautaz-browser.zip
find nautaz-browser -type d -name __pycache__ -prune -exec rm -rf {} +
find nautaz-browser -type f -not -name '*.pyc' | LC_ALL=C sort \
    | TZ=UTC xargs touch -t 202601010000
find nautaz-browser -type f -not -name '*.pyc' | LC_ALL=C sort | zip -X -q nautaz-browser.zip -@
echo "skills/nautaz-browser.zip ($(stat -c %s nautaz-browser.zip) bytes)"
