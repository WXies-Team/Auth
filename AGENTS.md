# AGENTS.md — Auth

Rust 1.100.1 + MySQL 统一账号服务（`auth.horatio.cn`）：注册登录、邮箱验证码、TOTP/Passkey、JWT 会话与管理后台，供两个日记应用共用。

## 命令

- 本地最小编译认证（编写代码时只跑这些）：服务端 `cargo +1.100.1 check --locked --all-targets`；改前端/图标后 `cd web && npm run build`（缺依赖先 `npm ci --prefer-offline --no-audit --no-fund --no-update-notifier`）
- 完整构建必须交给 GitHub Actions：`.github/workflows/deploy-server.yml` 调 `ci/build-server.sh`，执行 `npm ci` + 前端构建 + `cargo test --locked` + release 构建并打包 `dist/server.tar`（含 `internal/ui/dist` 与 `internal/ui/static`）；部署时 `AUTH_UI_DIR` 指向安装目录下 `internal/ui` 的绝对路径。
- 本地不运行 `ci/build-server.sh`、`cargo test` 全量流程或 `cargo build --release` 打包。
- 本地运行需要 MySQL 与 `MYSQL_DSN`、`JWT_SECRET`、`TOTP_ENC_KEY`、`OIDC_SIGNING_KEY_FILE`、`INTERNAL_HOOK_TOKEN`。

## 硬约束

- 发版/部署：`deploy-server.yml` 的 main push 与手动运行只测试打包、不上线；上线/回滚须人工联合审批并三仓整批切换。包去掉 `server/` 首层，以安装目录为 cwd，程序 `bin/server`；`MYSQL_DSN` 用 `mysql://` URL；保留 `127.0.0.1:8868`；`bash ci/check-ready.sh` 只接受 `/readyz` 200/204。
- 登录/注册/发码接口的 `app` 字段就是 JWT `aud`，白名单为 CalorieDiary / ExpenseDiary；新增应用同时改这里与下游服务。
- 删号逐个调用日记应用钩子并保留 7 天宽限；任一钩子失败返回 503 并中止。
- `JWT_SECRET` 与 `TOTP_ENC_KEY` 各 ≥32 字节，否则拒绝启动；`TOTP_ENC_KEY` 丢失会让所有 TOTP 失效，只剩恢复码。
- `/internal/*` 只允许回环或可信网络，其余 403；部署配置存 `app_config`（10s 缓存），代码不写死密钥。
- 安全模型：根管理员钉 uid 不钉邮箱；会话是 JWT + 服务端会话行混合态；Passkey challenge 单次使用、精确校验 origin；IP 定位离线优先，IPv6 按 /64 前缀。
- 界面：间距 4/8/12/16/24/32，字号 12/14/16/18/20/24，正文 14/20；动效 token 只在 `web/src/index.css` 的 `--motion-*`；窄屏弹窗是底部弹层。
- OAuth 文案：应用名裸写不加「」；返回按钮写应用名，取不到退到域名，再退到 `返回 Auth 控制台`；名称与域名并列写 `名称（域名）`。
- 图标源 `web/public/icons/icon.svg`；邮件品牌图由 `node scripts/mail-logos.mjs` 栅格化到 `internal/ui/static/brand/`（128px 带投影）；改完跑 `cd web && npm run build`。
- 先问：切换 `totp_enforce_apps`、新增配置键、改 MFA/会话策略、新增依赖或改 `.github/workflows/`。
- 禁止：提交真实密钥或 `.env`；不足 32 字节的 JWT/TOTP 密钥；通过 nginx 暴露 `/internal/*` 或把 `BIND_ADDR` 改离 `127.0.0.1`；未同时更新两个日记客户端就改端点 JSON 结构。

## 验证

- 编写代码时本地只跑最小 build 验证并汇报：`cargo +1.100.1 check --locked --all-targets`；改前端/图标后 `cd web && npm run build`；端点 JSON 变更与两个日记客户端同批；diff 中无 `.env` 或真实密钥。
- 完整 build、测试与 `dist/server.tar` 打包必须交给 GitHub Actions（`.github/workflows/deploy-server.yml`）；本地不运行 `ci/build-server.sh` 或 release 打包，需要完整产物时手动触发 workflow。
- 未运行的检查注明；同一失败检查连续两次不过，停下报告假设与下一步。
