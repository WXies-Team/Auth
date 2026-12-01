# AGENTS.md — auth

Go + MySQL 统一账号服务，域名 `auth.horatio.cn`：注册登录、邮箱验证码、TOTP/Passkey、JWT 会话与管理后台，供两个日记应用共用。推送 `main` 跑 `build.yml`（构建 + 测试），Go 路径改动再跑 `deploy-server.yml`，在自托管 runner 上重新部署。本文件只写本仓事实，语言版式与边界见全局规则。

## 命令

| 用途 | 命令 |
| --- | --- |
| 构建 | `go build ./...` |
| 前端构建 | `cd web && npm ci && npm run build`（产物进 `internal/ui/dist`，随二进制嵌入） |
| 前端测试 | `cd web && npm test`；端到端 `cd web && npm run e2e`（Playwright + axe，mock API，不依赖 MySQL） |
| 测试（CI 门禁） | `go test ./...`（无 `TEST_MYSQL_DSN` 时数据库测试跳过） |
| 单个测试 | `go test ./... -run <Name>` |
| 静态检查 | `go vet ./...`（见 README，不在 CI 里） |
| 打包与部署 | `ci/build-server.sh` → `dist/server.tar`；`ci/deploy-server.sh dist/server.tar` |
| 本地运行 | 复制 `.env.example` → `.env`，设置 `MYSQL_DSN`、`JWT_SECRET`、`TOTP_ENC_KEY`；监听 `127.0.0.1:8868`（前面是 nginx TLS） |

本地起服务需要 MySQL 与三项环境变量，缺一项就起不来。

## 领域规则

### 账号与应用

- 登录、注册、发码接口的 `app` 字段就是 JWT 的 `aud`，由 `internal/auth/auth.go` 的 `allowedApps` 白名单到 `CalorieDiary`/`ExpenseDiary`；新增应用同时改这里与下游服务。
- 删号时逐个调用日记应用的钩子并遵守 7 天宽限（见 `~/.config/opencode/docs/sister-repos.md`）；任一钩子失败返回 503 并中止。
- `JWT_SECRET` 与 `TOTP_ENC_KEY` 各需 ≥32 字节，否则服务拒绝启动；`TOTP_ENC_KEY` 丢失会让所有已绑定 TOTP 失效，只剩恢复码。

### 内部接口

- `/internal/*` 只允许回环或可信网络访问，其余返回 403。
- 部署配置写在 `app_config`（10s 缓存），代码里不写死密钥。

### 界面

- 间距只用 4/8/12/16/24/32：卡片内边距 16（`sm` 起 24）、页面区块间距 24、表格单元格 `px-4 py-3`、列表行 `px-4 py-4 sm:px-6`；字号只有 12/14/16/18/20/24，正文 14/20；窄屏控件高 40、抽屉导航行 44。
- OAuth 文案：应用名一律裸写（不加「」）；返回按钮写应用名（`返回 奇奇岛护照`），拿不到应用名才退到域名、再没有就 `返回 Auth 控制台`；名称与域名并列时写成 `名称（域名）`（域名只在授权说明里出现）。
- 公开页（登录/注册/邀请/同意屏/错误页）统一版式：品牌在卡片正上方、间距 24，整组视觉居中；整页级卡片用「200ms 后出骨架」，列表/表单页用即时骨架并与真实行高对齐，避免卡片先短后长闪一下。
- 动效只有一套 token（`web/src/index.css` 的 `--motion-*` / `--ease-*`）；页面切换只做入场，不做新旧交叉淡入；窄屏（<640px）弹窗是从底部滑入的弹层。

### 图标

- 源 `web/public/icons/icon.svg`，由 `/home/Horatio/brand-icons/build.mjs` 写入，规则见 `~/.config/opencode/docs/icons.md`。
- 邮件品牌图：`node scripts/mail-logos.mjs` 从各产品图标栅格化到 `internal/ui/static/brand/`，128px 带投影。
- 改完跑 `go test ./...`（静态路由与品牌资产断言）与 `cd web && npm run build`（`dist` 才带新文件）。

## 按需阅读

| 任务 | 读什么 |
| --- | --- |
| 端点、管理后台、`app_config` 配置表、本地命令、部署目标 | `README.md` |
| 跨仓账号、发布、文案规则 | `~/.config/opencode/docs/sister-repos.md`；接入 `~/.config/opencode/docs/auth-onboarding.md` |
| 网页 UI 调研 | `docs/ui-research-2026-10.md` |
| 部署语义与排除 | `~/.config/opencode/docs/deploy.md` |
| 全局规则 | `~/.config/opencode/AGENTS.md` |

## 边界

### 始终

- 改界面 token、文案或动效数值时，短链项目取同一份值。

### 先问

- 切换 `totp_enforce_apps`（唯一改变旧客户端行为的开关）、新增配置键、改 MFA 或会话策略。
- 新增依赖，或改 `.github/workflows/`。

### 禁止

- 提交真实密钥或 `.env`；使用不足 32 字节的 JWT 与 TOTP 密钥——至少生成 32 字节随机值。
- 通过 nginx 暴露 `/internal/*`，或把 `BIND_ADDR` 改离 `127.0.0.1`。
- 未同时更新两个日记客户端就改端点 JSON 结构。

## 完成标准

- `go build ./...`、`go vet ./...`、`go test ./...` 本地通过。
- 端点 JSON 变更与两个日记客户端同批。
- diff 里没有 `.env` 或真实密钥。
