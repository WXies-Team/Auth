#!/usr/bin/env bash
# CI → 生产机部署统一账号服务（Supervisord）。
# 本脚本负责：解包 → mv -T 换 $BASE_DIR/bin/server → 重启 → 健康检查。失败即红，没有回滚。
#（照抄热量日记服务的同款脚本，只改默认端口与进程名——部署形态完全一致。）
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

STAGING="$BASE_DIR/bin/.staging"
LOG_BASE="/www/server/panel/plugin/supervisor/log/$PROGRAM"

echo "== upload =="
run_ssh "mkdir -p '$STAGING'"
run_scp "$TAR_FILE" "$STAGING/server.tar"

# 产物只有一个静态二进制，直接落到 $BASE_DIR/bin/server。
# 先解到 staging 再 mv -T 换 inode：覆盖写正在运行的可执行文件会 ETXTBSY。
echo "== install =="
run_ssh "set -e; cd '$STAGING' && tar -xf server.tar --strip-components=1 && rm -f server.tar" \
  && run_ssh "mv -Tf '$STAGING/bin/server' '$BASE_DIR/bin/server' && chmod 755 '$BASE_DIR/bin/server' && printf '%s\n' '$RELEASE' > '$BASE_DIR/bin/BUILD'" \
  || { echo "::error::安装失败" >&2; exit 1; }

echo "== restart =="
run_ssh "$SUPERVISORCTL restart '$PROGRAM:*'" \
  || { echo "::error::重启失败，不做任何自动处置" >&2; exit 1; }
# spawn error 时拉出面板里的 supervisor 日志，便于 CI 里直接定位
run_ssh "$SUPERVISORCTL status '$PROGRAM:*' || true"
run_ssh "tail -n 80 '$LOG_BASE.out.log' 2>/dev/null || tail -n 80 '$LOG_BASE.err.log' 2>/dev/null || true"

echo "== health check =="
OK=0
for _ in $(seq 1 15); do
  if run_ssh "curl -fsS http://127.0.0.1:$APP_PORT/health >/dev/null" 2>/dev/null; then OK=1; break; fi
  sleep 2
done
[ "$OK" = 1 ] || { echo "::error::health check failed after 30s，不做任何自动处置" >&2; exit 1; }

run_ssh "rm -rf '$STAGING'" || true

echo "deployed: $BASE_DIR/bin/server ($RELEASE, health OK)"
