#!/usr/bin/env bash
# 供生产服务器端部署后健康检查使用；不跟随重定向，不使用代理。
set -euo pipefail
code=$(curl -q --noproxy '*' -sS --max-time 3 -o /dev/null -w '%{http_code}' http://127.0.0.1:8868/readyz)
case "$code" in
  200|204) exit 0 ;;
  *) echo "Auth /readyz: HTTP $code" >&2; exit 1 ;;
esac
