#!/usr/bin/env bash
# 生产机回滚：把服务切到另一个槽——先起对方槽、确认已 bind 且健康，再停当前槽。
# 全程端口都有进程在听，所以是无缝回滚（前提是服务端的 SO_REUSEPORT）。
# 共用助手在 ci/_deploy-lib.sh。
#
# 用法: ci/rollback-server.sh
set -euo pipefail
cd "$(dirname "$0")/.."
source ci/_deploy-lib.sh

trap deploy_key_cleanup EXIT
deploy_key_install

ACTIVE=$(active_slot)
[ "$ACTIVE" = "b" ] && TARGET=a || TARGET=b
P_TARGET=$(p_of "$TARGET")

if [ "$(ask_ssh "test -x '$BIN_DIR/$TARGET/server' && echo yes || echo no")" != "yes" ]; then
  echo "::error::$TARGET 槽没有可执行文件，无法回滚" >&2
  exit 1
fi

echo "== 回滚 $ACTIVE -> $TARGET =="
run_ssh "$SUPERVISORCTL start '$P_TARGET:*' || true"
if ! wait_overlap; then
  run_ssh "$SUPERVISORCTL stop '$P_TARGET:*' || true"
  echo "::error::$TARGET 槽起不来——保持 $ACTIVE 不动" >&2
  exit 1
fi

run_ssh "printf '%s\n' '$TARGET' > '$BIN_DIR/ACTIVE'"
run_ssh "$SUPERVISORCTL stop '$(p_of "$ACTIVE"):*'" || true
if ! healthy; then
  run_ssh "$SUPERVISORCTL start '$(p_of "$ACTIVE"):*'" || true
  run_ssh "printf '%s\n' '$ACTIVE' > '$BIN_DIR/ACTIVE'"
  echo "::error::切到 $TARGET 后仍不健康——已重新拉起 $ACTIVE 槽，需人工介入" >&2
  exit 1
fi

echo "rolled back: 现在跑 $TARGET 槽（$(slot_build "$TARGET")）"
