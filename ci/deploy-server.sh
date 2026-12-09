#!/usr/bin/env bash
# CI → 生产机部署统一账号服务（Supervisord）——两槽无缝切换。
#
# 布局：/www/project/Auth/bin/{a,b}/server 两槽，bin/ACTIVE 记下线的槽。
# 流程：装到空闲槽 → start 空闲槽 → 确认端口上监听数≥2（新进程真的 bind）→
#       写 ACTIVE → stop 旧槽（SIGTERM，服务端排空在途请求）。
# 任一步失败都不会动正在服务的槽；回滚见 ci/rollback-server.sh。
# 共用助手在 ci/_deploy-lib.sh。
#
# 用法: ci/deploy-server.sh <path/to/server.tar>
set -euo pipefail
cd "$(dirname "$0")/.."
source ci/_deploy-lib.sh

TAR_FILE=${1:?usage: deploy-server.sh <server.tar>}
RELEASE=$(git rev-parse --short=8 HEAD)
STAGING="$BIN_DIR/.staging"

cleanup() { run_ssh "rm -rf '$STAGING'" >/dev/null 2>&1 || true; deploy_key_cleanup; }
trap cleanup EXIT
deploy_key_install

ACTIVE=$(active_slot)
[ "$ACTIVE" = "b" ] && IDLE=a || IDLE=b      # 永远装到没上线的那个槽
P_IDLE=$(p_of "$IDLE")
echo "== install -> 槽 $IDLE（当前 $ACTIVE，commit $RELEASE）=="

run_ssh "mkdir -p '$STAGING' '$BIN_DIR/a' '$BIN_DIR/b'"
run_scp "$TAR_FILE" "$STAGING/server.tar"
# tar 首层是 server/，strip 一层后在 staging/bin/server；mv -T 落到槽内——rename(2) 原子，
# 也不会撞正在运行的 inode（直接 cp 覆盖会报 Text file busy）
run_ssh "set -e; cd '$STAGING' && tar -xf server.tar --strip-components=1 && rm -f server.tar" \
  && run_ssh "set -e; mv -Tf '$STAGING/bin/server' '$BIN_DIR/$IDLE/server' && chmod 755 '$BIN_DIR/$IDLE/server' && printf '%s\n' '$RELEASE' > '$BIN_DIR/$IDLE/BUILD'" \
  || { echo "::error::安装失败，$ACTIVE 槽继续服务" >&2; exit 1; }

echo "== start $P_IDLE =="
run_ssh "$SUPERVISORCTL start '$P_IDLE:*' || true"
if ! wait_overlap; then
  run_ssh "$SUPERVISORCTL status '$P_IDLE:*' || true; tail -n 40 '$LOG_BASE/$P_IDLE.err.log' 2>/dev/null || true"
  run_ssh "$SUPERVISORCTL stop '$P_IDLE:*' || true"
  echo "::error::新槽 $IDLE 未就绪（端口 $APP_PORT 监听数 $(listeners)）——$ACTIVE 槽继续服务，未切换" >&2
  exit 1
fi

echo "== 切 ACTIVE -> $IDLE，停旧槽 =="
run_ssh "printf '%s\n' '$IDLE' > '$BIN_DIR/ACTIVE'"
run_ssh "$SUPERVISORCTL stop '$(p_of "$ACTIVE"):*'" || true
if ! wait_healthy 15; then
  run_ssh "$SUPERVISORCTL start '$(p_of "$ACTIVE"):*'" || true
  run_ssh "printf '%s\n' '$ACTIVE' > '$BIN_DIR/ACTIVE'"
  echo "::error::切换后健康检查失败——已重新拉起 $ACTIVE 槽" >&2
  exit 1
fi

echo "deployed: 槽 $IDLE 跑 $RELEASE；槽 $ACTIVE 留着上一版，ci/rollback-server.sh 可无损切回"
