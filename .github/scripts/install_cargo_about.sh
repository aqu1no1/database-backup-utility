#!/usr/bin/env bash
set -euo pipefail

version=0.9.2
sha256=9099a59e820c38a68b9d65f300662a567d56562f9a10f6aa4c7e86c17c2566af
name="cargo-about-$version-x86_64-unknown-linux-musl"

curl -fsSL --retry 3 -o "$RUNNER_TEMP/about.tar.gz" \
  "https://github.com/EmbarkStudios/cargo-about/releases/download/$version/$name.tar.gz"
echo "$sha256  $RUNNER_TEMP/about.tar.gz" | sha256sum -c -
tar -C "$RUNNER_TEMP" -xzf "$RUNNER_TEMP/about.tar.gz"
echo "$RUNNER_TEMP/$name" >> "$GITHUB_PATH"
