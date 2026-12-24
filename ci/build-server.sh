#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

mkdir -p dist
stage=$(mktemp -d dist/stage.XXXXXXXX)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/server/bin"
export AUTH_BUILD_COMMIT="${GITHUB_SHA:-$(git rev-parse --verify HEAD 2>/dev/null || true)}"
(
  cd web
  npm ci --prefer-offline --no-audit --no-fund --no-update-notifier
  npm run build
)
test -s internal/ui/dist/index.html
test -s internal/ui/static/brand/auth-mail-128.png
mkdir -p "$stage/server/internal/ui"
cp -R internal/ui/{dist,static} "$stage/server/internal/ui/"
cp -R migrations "$stage/server/"

(
  cargo +1.100.1 test --locked
  cargo +1.100.1 build --locked --release --target-dir target --bin auth-server
)
install -m 755 target/release/auth-server "$stage/server/bin/server"
tar -cf "$stage/server.tar" -C "$stage" server
tar -tf "$stage/server.tar" server/bin/server server/internal/ui/dist/index.html server/internal/ui/static/brand/auth-mail-128.png
mv -f "$stage/server.tar" dist/server.tar
sha256sum dist/server.tar
