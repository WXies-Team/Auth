# Horatio 统一账号服务

`https://auth.horatio.cn` 使用 Rust 1.100.1、Axum、SQLx 和 MySQL 8。热量日记、开支日记、奇奇岛护照和屑涵短链通过系统浏览器登录。构建包包含 Rust 服务、网页、静态资源和迁移脚本。

## 本地构建与测试

```bash
cargo +1.100.1 test --locked
cargo +1.100.1 clippy --locked --all-targets -- -D warnings
bash ci/build-server.sh
```

打包脚本执行 `npm ci`、`npm run build`、Rust 测试和 release 构建，输出 `dist/server.tar`。Web 源码在 `web/`，Vite 会重建 `internal/ui/dist/`。离线定位库由 `internal/geoip/*.xdb` 编入程序，IPv6 按 `/64` 查询。

MySQL 集成测试只允许本机隔离库。用普通用户执行 `bash tools/test-mysql.sh /path/to/mysql/usr` 可创建独立实例。以下 `$instance` 指脚本输出的实例目录：

```bash
source "$instance/dsns.sh"
"$instance/client.sh" auth_test < migrations/000_base.sql
"$instance/client.sh" auth_test < migrations/001_oauth.sql
cargo +1.100.1 test --locked -- --include-ignored
```

两个日记仓的 `server/` 也可在同一 shell 下执行最后一条命令，分别使用 `expense_test`、`calorie_test`。全部验证完成后执行 `"$instance/client.sh" -e SHUTDOWN`。不要提交测试实例、凭据或构建产物。

## 进程配置

服务从环境变量读取配置，见 `.env.example`。从安装目录运行 `bin/server`，将 `AUTH_UI_DIR` 设为安装目录内 `internal/ui` 的绝对路径。

| 配置 | 要求 |
| --- | --- |
| `MYSQL_DSN` | `mysql://` 连接 URL。用户名、密码中的保留字符需按 URL 编码。 |
| `JWT_SECRET` | 至少 32 字节，保留原值以验证存量恢复码。 |
| `TOTP_ENC_KEY` | 保留原始 32 字节或对应的 64 位十六进制密钥，丢失后无法解密已绑定的 TOTP。 |
| `OIDC_SIGNING_KEY_FILE` | 独立 RSA 私钥文件，PKCS#8 PEM，至少 2048 位。限制文件读取权限，不放进应用包。 |
| `INTERNAL_HOOK_TOKEN` | 三个服务共享的随机令牌，至少 32 字节，以 HTTP 头安全字符表示。 |
| `EXPENSE_ANDROID_CERT_SHA256`、`CALORIE_ANDROID_CERT_SHA256` | 两个正式 APK 各自的公开签名证书指纹；多个指纹以逗号分隔。空值不声明该应用，禁止使用调试证书。 |

公开入口监听 `127.0.0.1:8868`，反向代理须保留原始 `Host`、覆盖客户端提供的真实 IP 头，禁用授权码、令牌和请求体日志。`GET /livez` 检查存活，`GET /readyz` 检查数据库及新版会话表。`bash ci/check-ready.sh` 仅接受 200、204。

`127.0.0.1:8869` 只供同机服务使用。禁止向外代理 `/internal/*`。除只读头像 `GET /internal/avatar/{uid}` 外，所有内部请求必须携带 `X-Internal-Token`。两个日记服务分别向 `POST /internal/verify` 提交 `{token,app}`，成功返回 `{uid,email,app}`。内部配置、AI 额度、联网搜索和账号并入也只走该监听。

`app_config` 保存 SMTP、注册开关、风险策略、推送管理令牌、模型及搜索配置。SMTP 使用 `mail_smtp_host`、`mail_smtp_port`、`mail_smtp_user`、`mail_smtp_pass`。注册默认关闭。注销地址必须分别配置；短链服务需在 FPM pool 注入同一 `INTERNAL_HOOK_TOKEN`：

| 键 | 地址 |
| --- | --- |
| `hook_calorie_diary` | `http://127.0.0.1:8866/internal/delete-user` |
| `hook_expense_diary` | `http://127.0.0.1:8867/internal/delete-user` |
| `hook_shortener` | `https://tio.fyi/internal/delete-user`（同机测试可用 `http://127.0.0.1:<port>/internal/delete-user`） |

## 登录与会话

OIDC 的 issuer 为 `https://auth.horatio.cn`，发现文档位于 `/.well-known/openid-configuration`。所有客户端使用授权码流程、PKCE S256、随机 `state` 和 `nonce`，请求 `openid email profile offline_access`。回调地址必须逐字匹配登记值。

1. 打开 `/oauth/authorize`，在 `/web/login` 完成登录。用户确认时提交与当前账号和 Web 会话绑定的单次事务，授权码有效期为 60 秒。
2. 表单提交到 `/oauth/token`。原生应用为公共客户端；两个 PHP 站点保留各自登记的客户端 ID、密钥和回调，使用 `client_secret_post`。
3. 通过 `/oauth/jwks` 校验 RS256 签名及 ID Token 的 issuer、客户端受众、时间和 nonce。`/oauth/userinfo` 只接受访问令牌，返回的 `sub` 必须与 ID Token 一致。账号归属以 `sub` 为准。
4. 访问令牌最长 10 分钟，受众为项目名。刷新令牌每次使用后轮换，重放会吊销整个会话。刷新空闲期限为 30 天，绝对期限最长 90 天，按项目策略缩短。退出时调用 `/oauth/revoke`。

Android 客户端为 `ExpenseDiary-android`、`CalorieDiary-android`，回调路径 `/native/{项目名}/android/callback`。核对 `/.well-known/assetlinks.json` 的包名和发布指纹，并在正式签名设备上验证 App Links。JVM 目标使用 `-desktop` 及 `/desktop/callback`，手动复制一次性回跳地址，凭据仅存于进程内。

用户中心 `/web/console` 提供资料、密码、邮箱、会话、Passkey、两步验证、应用授权、安全活动、导出和注销。Web 会话使用 `__Host-auth_web_v2`，空闲期限 7 天。写请求使用 `X-CSRF-Token`；授权确认表单单独检查来源及单次事务。

管理后台 `/web/admin/overview` 要求管理员角色、已验证的 MFA 和近期强认证。根管理员由 UID `5939716` 确定，仅根管理员可调整平台管理员。项目管理员按 `admin_scopes` 授权，回收最后一项权限后恢复普通用户。模拟登录为独立只读会话，最长 15 分钟。

注销申请立即撤销会话，保留 7 天宽限。到期后按热量日记、开支日记、短链服务的顺序调用清理钩子。缺少配置或任一调用失败时停止本次清理，保留账号以便重试。远端删除不随 Auth 事务回滚，三个钩子必须可重复调用。

## 联合切换与恢复

CI 只测试和打包。上线、回滚均须单独人工联合审批。

1. 记录三仓版本、包摘要、两个 PHP 接入版本、客户端版本、配置和备份恢复方案。在隔离副本上核对三库表结构、账号、凭证、日记数据、删除事件和离线修改。
2. `000_base.sql` 只用于空库。存量 Auth 库先与基线比对，差异未处理前停止。`001_oauth.sql` 增加会话证明、授权事务、授权与轮换表，以及授权请求的 `ip`、`user_agent` 列。该脚本可重复执行，会检测并补齐旧版预发布 `001` 已建表缺失的设备来源列。不要对存量库执行空库建表脚本。
3. 获批后暂停流量，停齐旧进程，完成备份并核实可恢复性，再按批准方案整批切换。旧会话失效，用户重新登录。禁止跨代并行、单仓切换、清空客户端本地数据。
4. 三个服务全部就绪后，验证登录、授权、刷新、跨项目拒绝、离线重传、退出及两个 PHP 站点，再恢复流量。任一环节失败保持停流，按审批方案整批恢复数据库、程序和配置。
