#!/usr/bin/env bash
# Core runs on any executor (design/adr/0092): tokio and sqlx must not be normal
# dependencies of kimun_core. Tokio may stay a dev-dependency for the tests;
# `-e normal` leaves dev-dependencies out of the tree. `--target all` and
# `--all-features` also catch a tokio that comes in through a Windows-only or
# macOS-only dependency, or through an optional feature such as `embeddings`.
set -euo pipefail
cd "$(dirname "$0")/../.."
tree=$(cargo tree -p kimun_core -e normal --target all --all-features --prefix none)
leaks=$(printf '%s\n' "$tree" | grep -E '^(tokio |sqlx)' | sort -u || true)
if [ -n "$leaks" ]; then
  echo "::error::kimun_core must not depend on tokio or sqlx (design/adr/0092):"
  echo "$leaks"
  exit 1
fi
echo "kimun_core has no tokio or sqlx dependency"
