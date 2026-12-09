#!/usr/bin/env bash
# CI → 生产机部署统一账号服务（Supervisord）——两槽无缝切换。
#
# 布局：/www/project/Auth/bin/{a,b}/server 两个槽，bin/ACTIVE 记下线的槽。
# 流程：装到空闲槽 → supervisorctl start 空闲槽 → 确认它已 bind（端口上监听数 ≥2）
#       且 /health 通过 → 写 ACTIVE → stop 旧槽（SIGTERM，服务端排空在途请求）。
# 任一步失败都不会动正在服务的槽；回滚用 ci/rollback-server.sh，同样是先起后停。
# 前提是服务端的 SO_REUSEPORT（见 cmd/server/reuseport_linux.go）。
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
STAGING="$BIN_DIR/.staging"

TMP_DIR="${RUNNER_TEMP:-${TMPDIR:-/tmp}}"
SSH_OPTS=(-i "$TMP_DIR/deploy_key" -p "$SSH_PORT" -o StrictHostKeyChecking=accept-new -o BatchMode=yes)
# 远端登录 shell 是 zsh（不分词，且会把 Auth:* 当 glob），统一经 bash 执行
run_ssh() { ssh "${SSH_OPTS[@]}" "$SERVER_USER@$SERVER_HOST" "bash -c $(printf '%q' "$1")"; }
ask_ssh() { run_ssh "$1" 2>/dev/null | tr -d '[:space:]'; }
run_scp() { scp -i "$TMP_DIR/deploy_key" -P "$SSH_PORT" -o StrictHostKeyChecking=accept-new -o BatchMode=yes "$1" "$SERVER_USER@$SERVER_HOST:$2"; }
cleanup() { run_ssh "rm -rf '$STAGING'" >/dev/null 2>&1 || true; rm -f "$TMP_DIR/deploy_key"; }
trap cleanup EXIT
install -m 600 /dev/null "$TMP_DIR/deploy_key"
printf '%s\n' "$SERVER_SSH_KEY" > "$TMP_DIR/deploy_key"

p_of() { [ "$1" = "a" ] && echo "$PROGRAM" || echo "${PROGRAM}B"; }
listeners() { ask_ssh "ss -Hlnt '( sport = :$APP_PORT )' | wc -l"; }
healthy() { run_ssh "curl -fsS -m 3 -o /dev/null http://127.0.0.1:$APP_PORT/health" >/dev/null 2>&1; }

ACTIVE=$(ask_ssh "cat '$BIN_DIR/ACTIVE' 2>/dev/null || echo a"); ACTIVE=${ACTIVE:-a}
if [ "$ACTIVE" = "b" ]; then IDLE=a; else IDLE=b; fi   # 永远装到没上线的那个槽
P_IDLE=$(p_of "$IDLE")
echo "== install -> 槽 $IDLE（当前 $ACTIVE，commit $RELEASE）=="

run_ssh "mkdir -p '$STAGING' '$BIN_DIR/a' '$BIN_DIR/b'"
run_scp "$TAR_FILE" "$STAGING/server.tar"
# tar 首层是 server/，strip 一层后在 staging/bin/server；mv -T 落到槽内（rename 原子，
# 也不会撞正在运行的 inode——直接 cp 覆盖会报 Text file busy）
run_ssh "set -e; cd '$STAGING' && tar -xf server.tar --strip-components=1 && rm -f server.tar" \
  && run_ssh "set -e; mv -Tf '$STAGING/bin/server' '$BIN_DIR/$IDLE/server' && chmod 755 '$BIN_DIR/$IDLE/server' && printf '%s\n' '$RELEASE' > '$BIN_DIR/$IDLE/BUILD'" \
  || { echo "::error::安装失败，$ACTIVE 槽继续服务" >&2; exit 1; }

echo "== start $P_IDLE =="
run_ssh "$SUPERVISORCTL start '$P_IDLE:*' || true"
READY=0
for _ in $(seq 1 20); do
  if [ "$(listeners)" -ge 2 ] && healthy; then READY=1; break; fi
  sleep 2
done
if [ "$READY" != 1 ]; then
  run_ssh "$SUPERVISORCTL status '$P_IDLE:*' || true; tail -n 40 '/www/server/panel/plugin/supervisor/log/$P_IDLE.err.log' 2>/dev/null || true"
  run_ssh "$SUPERVISORCTL stop '$P_IDLE:*' || true"
  echo "::error::新槽 $IDLE 未就绪（端口 $APP_PORT 监听数 $(listeners)）——$ACTIVE 槽继续服务，未切换" >&2
  exit 1
fi

echo "== 切 ACTIVE -> $IDLE，停旧槽 =="
run_ssh "printf '%s\n' '$IDLE' > '$BIN_DIR/ACTIVE'"
run_ssh "$SUPERVISORCTL stop '$(p_of "$ACTIVE"):*' || true"
OK=0
for _ in $(seq 1 15); do
  if healthy; then OK=1; break; fi
  sleep 2
done
if [ "$OK" != 1 ]; then
  run_ssh "$SUPERVISORCTL start '$(p_of "$ACTIVE"):*' || true"
  run_ssh "printf '%s\n' '$ACTIVE' > '$BIN_DIR/ACTIVE'"
  echo "::error::切换后健康检查失败——已重新拉起 $ACTIVE 槽" >&2
  exit 1
fi

echo "deployed: 槽 $IDLE 跑 $RELEASE；槽 $ACTIVE 留着上一版，ci/rollback-server.sh 可无损切回"
