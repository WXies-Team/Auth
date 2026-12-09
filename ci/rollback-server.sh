#!/usr/bin/env bash
# 生产机回滚：把 Auth 切到另一个槽——先起对方槽、确认已 bind 且健康，再停当前槽。
# 全程 8868/8869 都有进程在听，所以是无缝回滚（依赖服务端的 SO_REUSEPORT）。
#
# 必需 env:  SERVER_HOST SERVER_USER SERVER_SSH_KEY BASE_DIR
# 可选 env:  SSH_PORT APP_PORT SUPERVISORCTL PROGRAM
# 用法:      ci/rollback-server.sh
set -euo pipefail

: "${SERVER_HOST:?}" "${SERVER_USER:?}" "${SERVER_SSH_KEY:?}" "${BASE_DIR:?}"
SSH_PORT=${SSH_PORT:-22}
APP_PORT=${APP_PORT:-8868}
SUPERVISORCTL=${SUPERVISORCTL:-/www/server/panel/pyenv/bin/supervisorctl}
PROGRAM=${PROGRAM:-Auth}
BIN_DIR="$BASE_DIR/bin"

TMP_DIR="${RUNNER_TEMP:-${TMPDIR:-/tmp}}"
SSH_OPTS=(-i "$TMP_DIR/deploy_key" -p "$SSH_PORT" -o StrictHostKeyChecking=accept-new -o BatchMode=yes)
run_ssh() { ssh "${SSH_OPTS[@]}" "$SERVER_USER@$SERVER_HOST" "bash -c $(printf '%q' "$1")"; }
ask_ssh() { run_ssh "$1" 2>/dev/null | tr -d '[:space:]'; }
cleanup() { rm -f "$TMP_DIR/deploy_key"; }
trap cleanup EXIT
install -m 600 /dev/null "$TMP_DIR/deploy_key"
printf '%s\n' "$SERVER_SSH_KEY" > "$TMP_DIR/deploy_key"

p_of() { [ "$1" = "a" ] && echo "$PROGRAM" || echo "${PROGRAM}B"; }
listeners() { ask_ssh "ss -Hlnt '( sport = :$APP_PORT )' | wc -l"; }
healthy() { run_ssh "curl -fsS -m 3 -o /dev/null http://127.0.0.1:$APP_PORT/health" >/dev/null 2>&1; }

ACTIVE=$(ask_ssh "cat '$BIN_DIR/ACTIVE' 2>/dev/null || echo a"); ACTIVE=${ACTIVE:-a}
if [ "$ACTIVE" = "b" ]; then TARGET=a; else TARGET=b; fi
P_TARGET=$(p_of "$TARGET")

if [ "$(ask_ssh "test -x '$BIN_DIR/$TARGET/server' && echo yes || echo no")" != "yes" ]; then
  echo "::error::$TARGET 槽没有可执行文件，无法回滚" >&2
  exit 1
fi

echo "== 回滚 $ACTIVE -> $TARGET =="
run_ssh "$SUPERVISORCTL start '$P_TARGET:*' || true"
READY=0
for _ in $(seq 1 20); do
  if [ "$(listeners)" -ge 2 ] && healthy; then READY=1; break; fi
  sleep 2
done
if [ "$READY" != 1 ]; then
  run_ssh "$SUPERVISORCTL stop '$P_TARGET:*' || true"
  echo "::error::$TARGET 槽起不来——保持 $ACTIVE 不动" >&2
  exit 1
fi

run_ssh "printf '%s\n' '$TARGET' > '$BIN_DIR/ACTIVE'"
run_ssh "$SUPERVISORCTL stop '$(p_of "$ACTIVE"):*'"
if ! healthy; then
  run_ssh "$SUPERVISORCTL start '$(p_of "$ACTIVE"):*'"
  run_ssh "printf '%s\n' '$ACTIVE' > '$BIN_DIR/ACTIVE'"
  echo "::error::切到 $TARGET 后仍不健康——已重新拉起 $ACTIVE 槽，需人工介入" >&2
  exit 1
fi

echo "rolled back: 现在跑 $TARGET 槽（$(ask_ssh "cat '$BIN_DIR/$TARGET/BUILD' 2>/dev/null")）"
