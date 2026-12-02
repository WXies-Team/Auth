# AGENTS.md — auth

Go + MySQL 统一账号服务（`auth.horatio.cn`）：注册登录、邮箱验证码、TOTP/Passkey、JWT 会话与管理后台，供两个日记应用共用。推送 `main` 跑 `build.yml`，Go 路径改动再跑 `deploy-server.yml` 在自托管 runner 上重部署。

## 命令

| 用途 | 命令 |
| --- | --- |
| 构建 | `go build ./...` |
| 前端构建 | `cd web && npm ci && npm run build`（产物进 `internal/ui/dist`，随二进制嵌入） |
| 前端测试 | `cd web && npm test`；端到端 `cd web && npm run e2e` |
| 测试（CI 门禁） | `go test ./...`（无 `TEST_MYSQL_DSN` 时数据库测试跳过） |
| 单个测试 | `go test ./... -run <Name>` |
| 静态检查 | `go vet ./...`（见 README，不在 CI 里） |
| 打包与部署 | `ci/build-server.sh` → `dist/server.tar`；`ci/deploy-server.sh dist/server.tar` |
| 本地运行 | 复制 `.env.example` → `.env`，设置 `MYSQL_DSN`、`JWT_SECRET`、`TOTP_ENC_KEY`；监听 `127.0.0.1:8868` |

本地起服务需要 MySQL 与三项环境变量，缺一项起不来。

## 领域规则

- 登录、注册、发码接口的 `app` 字段就是 JWT `aud`，白名单在 `internal/auth/auth.go` 的 `allowedApps`：CalorieDiary / ExpenseDiary；新增应用同时改这里与下游服务。
- 删号逐个调用日记应用钩子并守 7 天宽限；任一钩子失败返回 503 并中止。
- `JWT_SECRET` 与 `TOTP_ENC_KEY` 各 ≥32 字节，否则拒绝启动；`TOTP_ENC_KEY` 丢失会让所有 TOTP 失效，只剩恢复码。
- `/internal/*` 只允许回环或可信网络，其余 403；部署配置写在 `app_config`（10s 缓存），代码不写死密钥。
- 根管理员钉 uid 不钉邮箱；会话是 JWT + 服务端会话行混合态；Passkey challenge 单次使用、精确校验 origin；IP 定位离线优先，IPv6 按 /64 前缀。
- 界面间距只用 4/8/12/16/24/32，字号只有 12/14/16/18/20/24，正文 14/20；动效只有 `web/src/index.css` 的 `--motion-*` 一套 token；窄屏弹窗是底部弹层。
- OAuth 文案：应用名裸写不加「」；返回按钮写应用名，取不到退到域名，再退到 `返回 Auth 控制台`；名称与域名并列写 `名称（域名）`。
- 图标源 `web/public/icons/icon.svg`，邮件品牌图由 `node scripts/mail-logos.mjs` 栅格化到 `internal/ui/static/brand/`，128px 带投影；改完跑 `go test ./...` 与 `cd web && npm run build`。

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

- `go build ./...`、`go vet ./...`、`go test ./...` 本地通过。
- 端点 JSON 变更与两个日记客户端同批。
- diff 里没有 `.env` 或真实密钥。
