#!/bin/bash
# The number of the newest published 2.x release of this repository ("latest" stays 0.47).
# Usage on GitHub: GH_TOKEN=… bash stack/kit/desktop/version.sh
set -euo pipefail
tag=$(gh release list -R "$GITHUB_REPOSITORY" --exclude-drafts --limit 30 --json tagName \
  -q '[.[].tagName|select(startswith("v2."))]|max_by(ltrimstr("v")|split(".")|map(tonumber))')
echo "${tag#v}"
