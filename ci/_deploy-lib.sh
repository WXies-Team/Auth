#!/usr/bin/env bash
# deploy-server.sh 与 rollback-server.sh 的共用部分：SSH 助手、槽位命名、健康探测。
# 不直接执行，靠 source 引入。

: "${SERVER_HOST:?SERVER_HOST is required}" \
  "${SERVER_USER:?SERVER_USER is required}" \
  "${SERVER_SSH_KEY:?SERVER_SSH_KEY is required}" \
  "${BASE_DIR:?BASE_DIR is required}"

SSH_PORT=${SSH_PORT:-22}
APP_PORT=${APP_PORT:-8868}
# 生产机的 supervisorctl 只在 aaPanel 的 pyenv 下（root 私有 0700），非交互 shell 的 PATH 里没有它
SUPERVISORCTL=${SUPERVISORCTL:-/www/server/panel/pyenv/bin/supervisorctl}
PROGRAM=${PROGRAM:-Auth}
LOG_BASE="/www/server/panel/plugin/supervisor/log"

BIN_DIR="$BASE_DIR/bin"
# 允许在 CI 之外手工执行：CI 用 RUNNER_TEMP，本地退回系统临时目录
TMP_DIR="${RUNNER_TEMP:-${TMPDIR:-/tmp}}"

SSH_OPTS=(-i "$TMP_DIR/deploy_key" -p "$SSH_PORT" -o StrictHostKeyChecking=accept-new -o BatchMode=yes)
# 远端登录 shell 是 zsh（不分词，且会把 Auth:* 当 glob），统一经 bash 执行
run_ssh() { ssh "${SSH_OPTS[@]}" "$SERVER_USER@$SERVER_HOST" "bash -c $(printf '%q' "$1")"; }
ask_ssh() { run_ssh "$1" 2>/dev/null | tr -d '[:space:]'; }
run_scp() { scp -i "$TMP_DIR/deploy_key" -P "$SSH_PORT" -o StrictHostKeyChecking=accept-new -o BatchMode=yes "$1" "$SERVER_USER@$SERVER_HOST:$2"; }

deploy_key_install() {
  install -m 600 /dev/null "$TMP_DIR/deploy_key"
  printf '%s\n' "$SERVER_SSH_KEY" > "$TMP_DIR/deploy_key"
}
deploy_key_cleanup() { rm -f "$TMP_DIR/deploy_key"; }

# 槽位 a 的 supervisor program 名就是 $PROGRAM，槽位 b 是 ${PROGRAM}B
p_of() { [ "$1" = "a" ] && echo "$PROGRAM" || echo "${PROGRAM}B"; }
active_slot() { local a; a=$(ask_ssh "cat '$BIN_DIR/ACTIVE' 2>/dev/null || echo a"); [ "$a" = "b" ] && echo b || echo a; }
slot_build() { ask_ssh "cat '$BIN_DIR/$1/BUILD' 2>/dev/null"; }

# 端口上有几个监听：SO_REUSEPORT 让新旧两槽能同时 bind，这是无缝切换的前提
listeners() { ask_ssh "ss -Hlnt '( sport = :$APP_PORT )' | wc -l"; }
healthy() { run_ssh "curl -fsS -m 3 -o /dev/null http://127.0.0.1:$APP_PORT/health" >/dev/null 2>&1; }

# 等新槽真的 bind 上（连库+迁移跑完才会 bind），不是只看进程活着
wait_overlap() {
  local i
  for i in $(seq 1 20); do
    if [ "$(listeners)" -ge 2 ] && healthy; then return 0; fi
    sleep 2
  done
  return 1
}

wait_healthy() {
  local i
  for i in $(seq 1 "${1:-15}"); do
    if healthy; then return 0; fi
    sleep 2
  done
  return 1
}
