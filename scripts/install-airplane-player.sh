#!/usr/bin/env bash
set -euo pipefail

miiru_root="$(cd "$(dirname "$0")/.." && pwd)"
player_root="${1:-$miiru_root/../airplane-player}"
player_root="$(cd "$player_root" && pwd)"
(cd "$player_root" && npm run package:miiru)
printf '%s\n' "Install the generated ZIP in Miiru under Settings → Plugins, then upload your cockpit GLB."
