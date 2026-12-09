#!/usr/bin/env bash
# CI → 生产机部署统一账号服务（Supervisord）。
# 测试由 workflow 前置步骤保证；本脚本负责上传/切换 symlink/健康检查（失败不回滚，打印人工回滚命令）。
#（照抄热量日记服务的同款脚本，只改默认端口与进程名——部署形态完全一致。）
#
# 必需 env:  SERVER_HOST SERVER_USER(root) SERVER_SSH_KEY BASE_DIR(Actions secret SERVER_BASE_DIR)
# 可选 env:  SSH_PORT(22) APP_PORT(8868) SUPERVISORCTL(supervisorctl) PROGRAM(Auth) KEEP_RELEASES(5)
# 用法:      ci/deploy-server.sh <path/to/server.tar>
set -euo pipefail

: "${SERVER_HOST:?SERVER_HOST is required}" \
  "${SERVER_USER:?SERVER_USER is required}" \
  "${SERVER_SSH_KEY:?SERVER_SSH_KEY is required}" \
  "${BASE_DIR:?BASE_DIR is required}"
TAR_FILE=${1:?usage: deploy-server.sh <server.tar>}
SSH_PORT=${SSH_PORT:-22}
APP_PORT=${APP_PORT:-8868}
# 生产机的 supervisorctl 只在 aaPanel 的 pyenv 下（root 私有 0700），非交互 shell 的 PATH 里没有它
SUPERVISORCTL=${SUPERVISORCTL:-/www/server/panel/pyenv/bin/supervisorctl}
PROGRAM=${PROGRAM:-Auth}
KEEP_RELEASES=${KEEP_RELEASES:-5}
RELEASE=$(git rev-parse --short=8 HEAD)

# 允许在 CI 之外手工执行：CI 用 RUNNER_TEMP，本地退回系统临时目录
TMP_DIR="${RUNNER_TEMP:-${TMPDIR:-/tmp}}"

SSH_OPTS=(-i "$TMP_DIR/deploy_key" -p "$SSH_PORT" -o StrictHostKeyChecking=accept-new -o BatchMode=yes)
# 远端登录 shell 可能是 zsh（不分词），强制经 bash 执行以支持 $SUPERVISORCTL 等多词变量
run_ssh() { ssh "${SSH_OPTS[@]}" "$SERVER_USER@$SERVER_HOST" "bash -c $(printf '%q' "$1")"; }
run_scp() { scp -i "$TMP_DIR/deploy_key" -P "$SSH_PORT" -o StrictHostKeyChecking=accept-new -o BatchMode=yes "$1" "$SERVER_USER@$SERVER_HOST:$2"; }

cleanup_key() { rm -f "$TMP_DIR/deploy_key"; }
cleanup_key
trap cleanup_key EXIT

install -m 600 /dev/null "$TMP_DIR/deploy_key"
printf '%s\n' "$SERVER_SSH_KEY" > "$TMP_DIR/deploy_key"

echo "== upload =="
run_ssh "mkdir -p '$BASE_DIR/releases/$RELEASE'"
run_scp "$TAR_FILE" "$BASE_DIR/releases/$RELEASE/server.tar"

echo "== extract =="
run_ssh "set -e; cd '$BASE_DIR/releases/$RELEASE' && tar -xf server.tar --strip-components=1 && rm server.tar && chmod +x bin/server"

OLD=$(run_ssh "readlink '$BASE_DIR/current' || true")
echo "current -> ${OLD:-<none>}  |  new: releases/$RELEASE"

# 不再自动回切：releases/ 全留着，失败时把人工回滚的命令打出来。
HINT="ln -sfn '${OLD:-<上一个 release>}' '$BASE_DIR/current' && $SUPERVISORCTL restart '$PROGRAM:*'"

echo "== switch & restart =="
run_ssh "ln -sfn '$BASE_DIR/releases/$RELEASE' '$BASE_DIR/current' && $SUPERVISORCTL restart '$PROGRAM:*'" \
  || { echo "::error::切换或重启失败，服务仍指向 ${OLD:-<none>}；排查后人工执行：$HINT" >&2; exit 1; }
# spawn error 时拉出服务端日志，便于 CI 里直接定位
run_ssh "$SUPERVISORCTL status '$PROGRAM:*' || true"
run_ssh "tail -n 80 '$BASE_DIR/current/logs/server.log' 2>/dev/null || tail -n 80 '$BASE_DIR/current/server.log' 2>/dev/null || journalctl -u auth -n 80 --no-pager 2>/dev/null || true"

echo "== health check =="
OK=0
for _ in $(seq 1 15); do
  if run_ssh "curl -fsS http://127.0.0.1:$APP_PORT/health >/dev/null" 2>/dev/null; then OK=1; break; fi
  sleep 2
done
[ "$OK" = 1 ] || { echo "::error::health check failed after 30s；人工回滚：$HINT" >&2; exit 1; }

echo "== prune (keep $KEEP_RELEASES) =="
run_ssh "cd '$BASE_DIR/releases' && ls -1t | tail -n +$((KEEP_RELEASES + 1)) | xargs -r rm -rf"

echo "deployed: $RELEASE -> $BASE_DIR/current (health OK)"
