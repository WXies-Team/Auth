#!/usr/bin/env bash
# CI → 生产机部署统一账号服务（Supervisord）。
# 流程：备份上一版 → mv -T 换 $BASE_DIR/bin/server → 重启 → 健康检查；不过则自动回滚。
# 生产机上只保留 2 个版本：bin/server（线上）与 bin/previous/server（上一版）。
#（与两个日记应用的 ci/release.py server-deploy 完全同构，只改默认端口与进程名。）
#
# 必需 env:  SERVER_HOST SERVER_USER(root) SERVER_SSH_KEY BASE_DIR(Actions secret SERVER_BASE_DIR)
# 可选 env:  SSH_PORT(22) APP_PORT(8868) SUPERVISORCTL(aaPanel pyenv 绝对路径) PROGRAM(Auth)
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
RELEASE=$(git rev-parse --short=8 HEAD)

BIN_DIR="$BASE_DIR/bin"
BIN="$BIN_DIR/server"
PREV="$BIN_DIR/previous"
STAGING="$BIN_DIR/.staging"
LOG_BASE="/www/server/panel/plugin/supervisor/log/$PROGRAM"

# 允许在 CI 之外手工执行：CI 用 RUNNER_TEMP，本地退回系统临时目录
TMP_DIR="${RUNNER_TEMP:-${TMPDIR:-/tmp}}"

SSH_OPTS=(-i "$TMP_DIR/deploy_key" -p "$SSH_PORT" -o StrictHostKeyChecking=accept-new -o BatchMode=yes)
# 远端登录 shell 是 zsh（不分词），强制经 bash 执行以支持 $SUPERVISORCTL 等多词变量
run_ssh() { ssh "${SSH_OPTS[@]}" "$SERVER_USER@$SERVER_HOST" "bash -c $(printf '%q' "$1")"; }
run_scp() { scp -i "$TMP_DIR/deploy_key" -P "$SSH_PORT" -o StrictHostKeyChecking=accept-new -o BatchMode=yes "$1" "$SERVER_USER@$SERVER_HOST:$2"; }

cleanup_key() { rm -f "$TMP_DIR/deploy_key"; }
cleanup_key
trap 'cleanup_key; rm -rf "$STAGING" 2>/dev/null || true' EXIT

install -m 600 /dev/null "$TMP_DIR/deploy_key"
printf '%s\n' "$SERVER_SSH_KEY" > "$TMP_DIR/deploy_key"

wait_healthy() {  # $1 = 轮数，每轮 2s
  local i
  for i in $(seq 1 "$1"); do
    if run_ssh "curl -fsS http://127.0.0.1:$APP_PORT/health >/dev/null" 2>/dev/null; then return 0; fi
    sleep 2
  done
  return 1
}

restart() {
  run_ssh "$SUPERVISORCTL restart '$PROGRAM:*'"
  run_ssh "$SUPERVISORCTL status '$PROGRAM:*' || true"
}

echo "== upload ($RELEASE) =="
run_ssh "mkdir -p '$STAGING'"
run_scp "$TAR_FILE" "$STAGING/server.tar"

# 产物只有一个静态二进制（tar 里就 server/bin/server 一个文件），落到固定路径。
# 生产机是 Ubuntu 26.04：ln 已换成 uutils coreutils，ln -sfn 是 unlink+create 会留空窗；
# mv -T 仍是 GNU rename(2) 的原子替换——所以不用 releases/+current symlink，全靠 rename。
echo "== unpack =="
run_ssh "set -e; cd '$STAGING' && tar -xf server.tar --strip-components=1 && rm -f server.tar && test -x bin/server" \
  || { echo "::error::解包失败" >&2; exit 1; }

echo "== keep previous =="
run_ssh "mkdir -p '$PREV'; rm -f '$PREV/rejected'; { [ -f '$BIN' ] && cp -p '$BIN' '$PREV/server' || true; }; { [ -f '$BIN_DIR/BUILD' ] && cp -p '$BIN_DIR/BUILD' '$PREV/BUILD' || true; }"

echo "== install =="
run_ssh "mv -Tf '$STAGING/bin/server' '$BIN' && chmod 755 '$BIN' && printf '%s\n' '$RELEASE' > '$BIN_DIR/BUILD'" \
  || { echo "::error::安装失败" >&2; exit 1; }

echo "== restart =="
restart || { echo "::error::重启失败" >&2; exit 1; }
run_ssh "tail -n 60 '$LOG_BASE.out.log' 2>/dev/null || tail -n 60 '$LOG_BASE.err.log' 2>/dev/null || true"

echo "== health check =="
if ! wait_healthy 15; then
  run_ssh "tail -n 60 '$LOG_BASE.err.log' 2>/dev/null || tail -n 60 '$LOG_BASE.out.log' 2>/dev/null || true"
  if ! run_ssh "test -f '$PREV/server'" 2>/dev/null; then
    echo "::error::health check 未通过，且 $PREV/server 不存在——没有上一版可回滚" >&2
    exit 1
  fi
  echo "== rollback =="
  run_ssh "set -e; mv -Tf '$BIN' '$PREV/rejected' && mv -Tf '$PREV/server' '$BIN' && { [ -f '$PREV/BUILD' ] && mv -Tf '$PREV/BUILD' '$BIN_DIR/BUILD' || true; }"
  restart
  if wait_healthy 10; then
    echo "::error::health check 未通过，已回滚到上一版（坏版本留在 $PREV/rejected）" >&2
  else
    echo "::error::health check 未通过，回滚后仍不健康——需要人工介入：$SUPERVISORCTL status '$PROGRAM:*'" >&2
  fi
  exit 1
fi

echo "deployed: $BIN ($RELEASE, health OK)  上一版留在 $PREV/"
