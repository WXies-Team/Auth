# AGENTS.md — auth

Rust 1.100.1 + MySQL 统一账号服务（`auth.horatio.cn`）：注册登录、邮箱验证码、TOTP/Passkey、JWT 会话与管理后台，供两个日记应用共用。

## 命令

- `cargo +1.100.1 test --locked`；`cargo +1.100.1 build --locked --release --bin auth-server`。
- `ci/build-server.sh`：在 `web/` 执行 `npm ci` 和 `npm run build`，测试并打包到 `dist/server.tar`，包含 `internal/ui/dist` 和 `internal/ui/static`。设置 `AUTH_UI_DIR` 为安装目录下 `internal/ui` 的绝对路径。
- 本地运行需要 MySQL、`MYSQL_DSN`、`JWT_SECRET`、`TOTP_ENC_KEY`、`OIDC_SIGNING_KEY_FILE`、`INTERNAL_HOOK_TOKEN`。
- `deploy-server.yml` 的 main push 和手动运行只测试、打包，不上线。三仓 runner 共用 HORATIO-DEV，服务端构建共用 `$HOME/.horatio-rust-server.lock`。
- 上线与回滚均须另行人工联合审批：记录三仓 commit、包摘要、数据库备份与恢复方案，暂停流量并停齐旧进程后整批切换，禁止跨代并行或单仓切换。三服务全部就绪且联调通过才恢复流量；失败保持停流，按批准方案整批恢复数据、程序和配置。
- 包去掉 `server/` 首层后以安装目录为 cwd，程序 `bin/server`；`MYSQL_DSN` 使用 `mysql://` URL，保留 `127.0.0.1:8868`。`bash ci/check-ready.sh` 检查本机 `/readyz`，仅接受 200、204。

## 领域规则

- 登录、注册、发码接口的 `app` 字段就是 JWT `aud`，服务端白名单为 CalorieDiary / ExpenseDiary；新增应用同时改这里与下游服务。
- 删号逐个调用日记应用钩子并守 7 天宽限；任一钩子失败返回 503 并中止。
- `JWT_SECRET` 与 `TOTP_ENC_KEY` 各 ≥32 字节，否则拒绝启动；`TOTP_ENC_KEY` 丢失会让所有 TOTP 失效，只剩恢复码。
- `/internal/*` 只允许回环或可信网络，其余 403；部署配置写在 `app_config`（10s 缓存），代码不写死密钥。
- 根管理员钉 uid 不钉邮箱；会话是 JWT + 服务端会话行混合态；Passkey challenge 单次使用、精确校验 origin；IP 定位离线优先，IPv6 按 /64 前缀。
- 界面间距只用 4/8/12/16/24/32，字号只有 12/14/16/18/20/24，正文 14/20；动效只有 `web/src/index.css` 的 `--motion-*` 一套 token；窄屏弹窗是底部弹层。
- OAuth 文案：应用名裸写不加「」；返回按钮写应用名，取不到退到域名，再退到 `返回 Auth 控制台`；名称与域名并列写 `名称（域名）`。
- 图标源 `web/public/icons/icon.svg`，邮件品牌图由 `node scripts/mail-logos.mjs` 栅格化到 `internal/ui/static/brand/`，128px 带投影；改完跑 `cd web && npm run build`。

## 边界

### 始终

- 改界面 token、文案或动效数值时，短链项目取同一份值。

### 先问

- 切换 `totp_enforce_apps`、新增配置键、改 MFA 或会话策略。
- 新增依赖或改 `.github/workflows/`。

### 禁止

- 提交真实密钥或 `.env`；使用不足 32 字节的 JWT / TOTP 密钥。
- 通过 nginx 暴露 `/internal/*`，或把 `BIND_ADDR` 改离 `127.0.0.1`。
- 未同时更新两个日记客户端就改端点 JSON 结构。

## 完成标准

- `ci/build-server.sh` 本地通过。
- 端点 JSON 变更与两个日记客户端同批。
- diff 里没有 `.env` 或真实密钥。
