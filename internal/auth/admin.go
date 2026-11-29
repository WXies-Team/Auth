package auth

import (
	"database/sql"
	"errors"
	"fmt"
	"log/slog"
	"math"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"time"

	"github.com/WXies-Team/Auth/internal/db"
	"github.com/WXies-Team/Auth/internal/geoip"
	"github.com/WXies-Team/Auth/internal/protocol"
)

// 管理后台的口径（规格 A2.5）：
//
//	授权判定在路由层（requireAdmin 每请求现查 + 强制 MFA + reauth 2 小时窗），
//	本文件只管数据操作与「管理动作必记审计」；
//	配置中心**写而不显**：secret 键只回 configured + 末 4 位，改动只记 key。
const (
	// adminRoleUser / adminRoleAdmin 是 users.role 的两值（deny-by-default：新用户恒 user）。
	adminRoleUser  = "user"
	adminRoleAdmin = "admin"

	// adminMaxPage 是后台列表的页大小上限；默认页 20，一页放得下且不用懒加载。
	adminMaxPage = 100
	// adminMaxConfigValue 是单个配置值的字节数上限：app_config.value 是 TEXT，
	// 放开到 64KB 等于给「手滑粘了一整个文件」留门，4KB 覆盖真实密钥与地址绰绰有余。
	adminMaxConfigValue = 4096
)

// 根平台管理员的身份锚点（2026-11 作者拍板：auth uid 5939716 为根管理员）。
//
// **按 uid 钉死，不按邮箱**：uid 是账号的权威标识（改绑邮箱不改 uid），而邮箱
// 在「换绑/规范化/大小写」上都有漂移面。业界同类系统的破窗账号（Google Cloud
// super admin、AWS root user）也是「一个唯一的、预先指定的主体」，不是「谁先
// 注册/谁叫 admin 谁就是」；差别在于我们**只钉身份标识、不钉任何凭据**——没有
// 硬编码口令（CWE-798 禁止的是凭据，不是主体 id），登录仍走密码/验证码/
// Passkey + MFA + 2 小时强认证窗。
//
// 出处：Google Cloud《Super administrator account best practices》
// https://cloud.google.com/resource-manager/docs/super-admin-best-practices
// （super admin 应当唯一、受 MFA 保护、与日常账号分离）；
// CWE-798 只把「硬编码凭据」列为缺陷，身份常量本身不是凭据。
//
// RootSuperEmail 是**兜底**：仅在库里还没有 RootUID 行时（空库首启、测试先建
// 服务后建号、历史部署尚未迁到 5939716）按邮箱解析一次并缓存 uid。解析成功后
// 一律以缓存 uid 为准——根账号之后换绑邮箱不失权，所以这里**不**要求库里的
// RootUID 行当前仍用兜底邮箱。部署前的一次性核对（确认 5939716 这一行确实是
// 根账号，而不是某个恰好抽到该号的存量账号）见 docs/backend-research-2026-11.md。
const (
	RootUID        int64  = 5939716
	RootSuperEmail string = "hs@horatio.cn"
)

// AdminUser 是后台用户列表/详情的一行。
//
// B5 资料三件套的回执口径（载荷权衡）：列表带 nickname / avatarColor / hasAvatar——
// avatarImage 解码上限 700KB ≈ 95 万字符，进列表会让一页 20 行爆掉十几个 MB；
// 抽屉详情（AdminUserDetail）才带全量 avatarImage。
type AdminUser struct {
	UID          int64  `json:"uid"`
	Email        string `json:"email"`
	Role         string `json:"role"`
	CreatedAt    int64  `json:"createdAt"`
	TotpEnabled  bool   `json:"totpEnabled"`
	PasskeyCount int    `json:"passkeyCount"`
	// ScopeCount 是该用户持有的应用授权行数（admin_scopes）：普通用户恒 0，
	// app-admin 一眼能看出他管几个项目。按 uid IN 批量回填，不做 N+1。
	ScopeCount int `json:"scopeCount"`
	// Nickname / AvatarColor 与 internal/auth/profile.go 的 Profile 同名同形；
	// HasAvatar = avatar_image 非空（列表据此渲染「色块+首字」回退，不传图本身）。
	Nickname    string `json:"nickname"`
	AvatarColor int    `json:"avatarColor"`
	HasAvatar   bool   `json:"hasAvatar"`
	// Ban：列表前置状态——被封的账号不该点进详情才发现。UntilMs=0 表示永久。
	Ban *UserBanInfo `json:"ban,omitempty"`
	// IsRoot 标记该行是不是根平台管理员（唯一）。判定在服务端按 uid 做
	//（isRootAccount），UI 据此渲染「根管理员」徽标并锁定目标，不再抄 uid。
	IsRoot bool `json:"isRoot"`
}

type UserBanInfo struct {
	App     string `json:"app"`     // "*" = 全站
	UntilMs int64  `json:"untilMs"` // 0 = 永久
	Reason  string `json:"reason,omitempty"`
}

// AdminUserDetail 是用户详情：加凭证摘要、应用授权清单与活跃会话，够管理员判断
// 「要不要踢、该不该给权限」，不回任何口令散列。
// Bans 是 W2 封禁清单（契约 6 追加字段）：恒为数组（无封禁回 []，不回 null）。
// AvatarImage 是 B5 的全量头像（详情页 48px 头像用；空串 = 无头像，与列表的
// hasAvatar 同一事实的两种粒度）。
type AdminUserDetail struct {
	AdminUser
	HasPassword bool                   `json:"hasPassword"`
	Scopes      []string               `json:"scopes"`
	Sessions    []protocol.SessionInfo `json:"sessions"`
	Passkeys    []PasskeyInfo          `json:"passkeys"`
	Bans        []BanInfo              `json:"bans"`
	AvatarImage string                 `json:"avatarImage"`
}

// BanInfo 是 user_bans 一行的回执形态（GET /admin/users/{uid}.bans）。
// Until 是解除时刻毫秒：**0 = 永久封禁**。Reason 是管理员填写的原因（可能空串）。
type BanInfo struct {
	App    string `json:"app"`
	Until  int64  `json:"until"`
	Reason string `json:"reason"`
}

// AdminSession 是全站会话总览的一行（比用户自己的设备列表多出 uid/email）。
// ID 同 SessionInfo：**十进制字符串**输出（63 位雪花过不了浏览器 JSON.parse 的
// 53 位精度，路径里的会话 id 也按字符串传）。
// Nickname / AvatarColor（B5）：会话总览聚合行带昵称展示（无昵称前端回退邮箱，
// 无档案行回零值）；头像图不进会话行——同样出于载荷考虑（列表行只带色不带图）。
type AdminSession struct {
	ID         string `json:"id"`
	UID        int64  `json:"uid"`
	Email      string `json:"email"`
	App        string `json:"app"`
	Device     string `json:"device"`
	IP         string `json:"ip"`
	IPRegion   string `json:"ipRegion"`
	CreatedAt  int64  `json:"createdAt"`
	LastSeenAt int64  `json:"lastSeenAt"`
	// ExpiresAt / IdleExpiresAt 与 SessionInfo 同名同义（会话子系统重写新增的
	// 只增字段）：后台既要能按「谁快到期」排查，也要能解释为什么某行会消失。
	ExpiresAt     int64  `json:"expiresAt,omitempty"`
	IdleExpiresAt int64  `json:"idleExpiresAt,omitempty"`
	Nickname      string `json:"nickname"`
	AvatarColor   int    `json:"avatarColor"`
}

// ConfigItem 是配置中心的一条：secret 只回 configured + 末 4 位 hint，
// 非 secret 回全文（value）。hint 只对 secret 有值。
type ConfigItem struct {
	Key        string `json:"key"`
	Secret     bool   `json:"secret"`
	Configured bool   `json:"configured"`
	Value      string `json:"value,omitempty"`
	Hint       string `json:"hint,omitempty"`
}

// AIUsageDayTotal 是一天的用量（date = YYYY-MM-DD，count = 当日次数）。
// days 数组按**日期升序**铺满整个查询窗口、没用量的日期补 0——折线图要有连续的
// 时间轴，前端不必自己补齐（0 次是事实，不是造数）。
type AIUsageDayTotal struct {
	Date  string `json:"date"`
	Count int    `json:"count"`
}

// AIUsageGlobal 是全站当日用量与全站日限额（ai_daily_global）。用的是
// scope='global' 那一行——限额闸看的就是它，与看板同源同数。
type AIUsageGlobal struct {
	Used  int `json:"used"`
	Limit int `json:"limit"`
}

// AIUsageUserRow 是看板 per-user 的一行：today / range / share 三个用量视角，
// 加 limitToday（per-user 每日限额）——前端拿它与 today 直拼「剩 x/limit」进度条，
// 不必自己算。share 是**区间口径**：该用户区间用量 / 全站区间合计（0..1 比例）。
type AIUsageUserRow struct {
	UID        int64   `json:"uid"`
	Email      string  `json:"email"`
	Today      int     `json:"today"`
	Range      int     `json:"range"`
	Share      float64 `json:"share"`
	LimitToday int     `json:"limitToday"`
}

// AIUsageOverview 是 GET /admin/ai-usage（不带 uid）的回执。
//
//	today / yesterday / activeToday（今日有用量的人数）/ days / users 全部按
//	**user 层计数**聚合：super 视角 = 全站用户合计，app-admin 视角 = 授权项目
//	用户集合计；global 行是跨项目数据，app-admin 视角为 null（收权隐藏）；
//	defaultsUsed = 四档限额里还在走默认值的档数（0 = 全部显式配置过）。
type AIUsageOverview struct {
	Today        int               `json:"today"`
	Yesterday    int               `json:"yesterday"`
	ActiveToday  int               `json:"activeToday"`
	Global       *AIUsageGlobal    `json:"global"`
	DefaultsUsed int               `json:"defaultsUsed"`
	Days         []AIUsageDayTotal `json:"days"`
	Users        []AIUsageUserRow  `json:"users"`
}

// AIUsageUserDetail 是 GET /admin/ai-usage?days=N&uid=X 的钻取回执。
type AIUsageUserDetail struct {
	UID        int64             `json:"uid"`
	Email      string            `json:"email"`
	Today      int               `json:"today"`
	Days       []AIUsageDayTotal `json:"days"`
	LimitToday int               `json:"limitToday"`
}

// ---- 用户查询 ----

// AdminSearchUsers 按邮箱片段或精确 uid 搜用户，倒序分页。
// query 为空 = 列全部（后台首页的默认形态）。
func (s *Service) AdminSearchUsers(query string, limit, offset int) ([]AdminUser, int, error) {
	return s.AdminSearchUsersFiltered(query, "", nil, limit, offset)
}

// AdminSearchUsersFiltered 在 AdminSearchUsers 之上加两个**可选**过滤（契约缺口
// #2）：role 取 user/admin/super 三值（空 = 不限），banned 非 nil 时只回生效封禁
// /未封禁的用户。判定口径与 gate.go 的 denyIfBanned 同源：until_ms=0 永久或
// until_ms > now 才算生效，过期行不参与过滤（也不会被误报成封禁）。
//
// 条件全部占位符；role 先过白名单再进 SQL，非法值 400——不给 ?role=xxx 一个
// 静默回全量或 500 的入口。
func (s *Service) AdminSearchUsersFiltered(query, role string, banned *bool, limit, offset int) ([]AdminUser, int, error) {
	limit, offset = clampPage(limit, offset)
	if role != "" && role != adminRoleUser && role != adminRoleAdmin && role != adminRoleSuper {
		return nil, 0, badRequest("role 只能是 user、admin 或 super，请重新选择后重试")
	}
	const cols = "SELECT id, email, role, created_at FROM users"
	var (
		args []any
		cond string
	)
	if q := strings.TrimSpace(query); q != "" {
		// 纯数字（**全串校验**）按 uid 精确匹配（uid 是对外可见的标识），其余按
		// 邮箱片段 LIKE。fmt.Sscan 会把 "123abc" 按前缀解成 123——带字母的片段
		// 因此错走 uid 精确路、查无此行；strconv.ParseInt 全串不合格即回落 LIKE。
		// 片段里统配符转义交给 MySQL 的默认行为——查询来自管理员自己的输入，
		// 不构成注入面（参数全部占位符）。
		if _, err := strconv.ParseInt(q, 10, 64); err == nil {
			cond = " WHERE id = ?"
			args = append(args, q)
		} else {
			cond = " WHERE email LIKE ?"
			args = append(args, "%"+q+"%")
		}
	} else {
		cond = " WHERE 1=1"
	}
	if role != "" {
		cond += " AND role = ?"
		args = append(args, role)
	}
	if banned != nil {
		now := time.Now().UnixMilli()
		exists := "(SELECT 1 FROM user_bans b WHERE b.uid = users.id AND (b.until_ms = 0 OR b.until_ms > ?))"
		if *banned {
			cond += " AND EXISTS " + exists
		} else {
			cond += " AND NOT EXISTS " + exists
		}
		args = append(args, now)
	}
	var total int
	if err := s.pool.QueryRowContext(db.QueryCtx(), "SELECT COUNT(*) FROM users"+cond, args...).
		Scan(&total); err != nil {
		return nil, 0, fmt.Errorf("数用户: %w", err)
	}
	listArgs := append(append([]any{}, args...), limit, offset)
	rows, err := s.pool.QueryContext(db.QueryCtx(),
		cols+cond+" ORDER BY created_at DESC, id DESC LIMIT ? OFFSET ?", listArgs...)
	if err != nil {
		return nil, 0, fmt.Errorf("查用户: %w", err)
	}
	defer func() { _ = rows.Close() }()

	base := make([]AdminUser, 0, limit)
	for rows.Next() {
		var u AdminUser
		if err := rows.Scan(&u.UID, &u.Email, &u.Role, &u.CreatedAt); err != nil {
			return nil, 0, fmt.Errorf("读用户行: %w", err)
		}
		base = append(base, u)
	}
	if err := rows.Err(); err != nil {
		return nil, 0, fmt.Errorf("遍历用户: %w", err)
	}
	if err := s.fillUserSummaries(base); err != nil {
		return nil, 0, err
	}
	if err := s.fillUserBans(base); err != nil {
		return nil, 0, err
	}
	return base, total, nil
}

// fillUserBans 批量回填封禁状态：只认**仍生效**的行（until_ms=0 永久，或 > now），
// 过期的按未封处理——与 gate.go 的惰性判定同口径，列表不会报「封禁」而登录已放行。
// 全站封（app='*'）优先于单项目封。
func (s *Service) fillUserBans(users []AdminUser) error {
	if len(users) == 0 {
		return nil
	}
	ids := make([]any, 0, len(users))
	ph := make([]string, 0, len(users))
	for _, u := range users {
		ids = append(ids, u.UID)
		ph = append(ph, "?")
	}
	now := time.Now().UnixMilli()
	rows, err := s.pool.QueryContext(db.QueryCtx(),
		"SELECT uid, app, until_ms, reason FROM user_bans WHERE uid IN ("+strings.Join(ph, ",")+
			") AND (until_ms = 0 OR until_ms > ?)", append(ids, now)...)
	if err != nil {
		return fmt.Errorf("查封禁: %w", err)
	}
	defer func() { _ = rows.Close() }()
	found := map[int64]UserBanInfo{}
	for rows.Next() {
		var uid int64
		var b UserBanInfo
		if err := rows.Scan(&uid, &b.App, &b.UntilMs, &b.Reason); err != nil {
			return fmt.Errorf("读封禁: %w", err)
		}
		if prev, ok := found[uid]; ok && prev.App == "*" {
			continue // 已有全站封，项目封不覆盖
		}
		found[uid] = b
	}
	if err := rows.Err(); err != nil {
		return fmt.Errorf("遍历封禁: %w", err)
	}
	for i := range users {
		if b, ok := found[users[i].UID]; ok {
			bb := b
			users[i].Ban = &bb
		}
	}
	return nil
}

// fillUserSummaries 给一批用户补 TOTP / passkey / 应用授权摘要。全部按 uid IN
// 批量查，避免「每行两次查询」把列表页打成 N+1。
func (s *Service) fillUserSummaries(users []AdminUser) error {
	if len(users) == 0 {
		return nil
	}
	for i := range users {
		users[i].IsRoot = s.isRootAccount(users[i].UID)
	}
	ids := make([]any, 0, len(users))
	placeholders := make([]string, 0, len(users))
	for _, u := range users {
		ids = append(ids, u.UID)
		placeholders = append(placeholders, "?")
	}
	rows, err := s.pool.QueryContext(db.QueryCtx(),
		"SELECT user_id, COUNT(*) FROM totp_factors WHERE enabled = 1 AND user_id IN ("+strings.Join(placeholders, ",")+") GROUP BY user_id",
		ids...)
	if err != nil {
		return fmt.Errorf("查两步验证: %w", err)
	}
	defer func() { _ = rows.Close() }()
	enabled := map[int64]bool{}
	for rows.Next() {
		var uid int64
		var n int
		if err := rows.Scan(&uid, &n); err != nil {
			return fmt.Errorf("读两步验证: %w", err)
		}
		enabled[uid] = n > 0
	}
	if err := rows.Err(); err != nil {
		return err
	}

	rows2, err := s.pool.QueryContext(db.QueryCtx(),
		"SELECT user_id, COUNT(*) FROM passkeys WHERE rp_id = ? AND user_id IN ("+strings.Join(placeholders, ",")+") GROUP BY user_id",
		append([]any{passkeyRPID}, ids...)...)
	if err != nil {
		return fmt.Errorf("查 passkey: %w", err)
	}
	defer func() { _ = rows2.Close() }()
	counts := map[int64]int{}
	for rows2.Next() {
		var uid int64
		var n int
		if err := rows2.Scan(&uid, &n); err != nil {
			return fmt.Errorf("读 passkey: %w", err)
		}
		counts[uid] = n
	}
	if err := rows2.Err(); err != nil {
		return err
	}
	for i := range users {
		users[i].TotpEnabled = enabled[users[i].UID]
		users[i].PasskeyCount = counts[users[i].UID]
	}

	rows3, err := s.pool.QueryContext(db.QueryCtx(),
		"SELECT uid, COUNT(*) FROM admin_scopes WHERE uid IN ("+strings.Join(placeholders, ",")+") GROUP BY uid",
		ids...)
	if err != nil {
		return fmt.Errorf("查应用授权数: %w", err)
	}
	defer func() { _ = rows3.Close() }()
	scopeCounts := map[int64]int{}
	for rows3.Next() {
		var uid int64
		var n int
		if err := rows3.Scan(&uid, &n); err != nil {
			return fmt.Errorf("读应用授权数: %w", err)
		}
		scopeCounts[uid] = n
	}
	if err := rows3.Err(); err != nil {
		return err
	}
	for i := range users {
		users[i].ScopeCount = scopeCounts[users[i].UID]
	}

	// 资料三件套（B5）：nickname / avatarColor / hasAvatar 批量回填。avatarImage
	// 只取「有没有」（avatar_image IS NOT NULL AND <> ''）——列表不背 95 万字符的图。
	rows4, err := s.pool.QueryContext(db.QueryCtx(),
		"SELECT user_id, nickname, avatar_color,"+
			" (avatar_image IS NOT NULL AND avatar_image <> '') FROM user_profile WHERE user_id IN ("+strings.Join(placeholders, ",")+")",
		ids...)
	if err != nil {
		return fmt.Errorf("查用户档案: %w", err)
	}
	defer func() { _ = rows4.Close() }()
	type profileRow struct {
		nickname string
		color    int
		hasImage bool
	}
	profiles := map[int64]profileRow{}
	for rows4.Next() {
		var uid int64
		var p profileRow
		var hasImg int
		if err := rows4.Scan(&uid, &p.nickname, &p.color, &hasImg); err != nil {
			return fmt.Errorf("读用户档案行: %w", err)
		}
		p.hasImage = hasImg == 1
		profiles[uid] = p
	}
	if err := rows4.Err(); err != nil {
		return err
	}
	for i := range users {
		if p, ok := profiles[users[i].UID]; ok {
			users[i].Nickname = p.nickname
			users[i].AvatarColor = p.color
			users[i].HasAvatar = p.hasImage
		}
	}
	return nil
}

// AdminUserDetail 取单个用户的详情：身份 + 凭证摘要 + 应用授权 + 活跃会话 + passkey
// 列表。查无此 uid 回 404（与「不存在」同形，不区分）。
func (s *Service) AdminUserDetail(uid int64) (*AdminUserDetail, error) {
	var (
		u        AdminUser
		password sql.NullString
	)
	err := s.pool.QueryRowContext(db.QueryCtx(),
		"SELECT id, email, role, created_at, password_hash FROM users WHERE id = ?", uid).
		Scan(&u.UID, &u.Email, &u.Role, &u.CreatedAt, &password)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, &HTTPError{Code: 404, Message: "该用户不存在，请刷新用户列表后重试"}
	}
	if err != nil {
		return nil, fmt.Errorf("查用户: %w", err)
	}
	batch := []AdminUser{u}
	if err := s.fillUserSummaries(batch); err != nil {
		return nil, err
	}
	detail := &AdminUserDetail{AdminUser: batch[0], HasPassword: password.Valid && strings.TrimSpace(password.String) != ""}
	// 全量头像（B5，详情页 48px 头像）：无头像 / 无档案行回空串
	prof, perr := s.GetProfile(uid)
	if perr != nil {
		return nil, perr
	}
	if prof.AvatarImage != nil {
		detail.AvatarImage = *prof.AvatarImage
	}

	// 应用授权清单（app slug 数组）：与列表页的 scopeCount 同源，详情页给全量
	scopes, err := s.AdminScopes(uid)
	if err != nil {
		return nil, err
	}
	detail.Scopes = scopes

	// 用户详情是 super 的全量视角（详情页含跨 app 的会话与凭证），不传 app 过滤
	sessions, _, _, err := s.AdminListSessions(uid, nil, "", "", adminMaxPage, 0)
	if err != nil {
		return nil, err
	}
	detail.Sessions = make([]protocol.SessionInfo, 0, len(sessions))
	for _, it := range sessions {
		detail.Sessions = append(detail.Sessions, protocol.SessionInfo{
			ID: it.ID, App: it.App, Device: it.Device, IP: it.IP, IPRegion: it.IPRegion,
			CreatedAt: it.CreatedAt, LastSeenAt: it.LastSeenAt,
			// 会话总览与用户详情必须同形：总览行带绝对/空闲到期，详情行漏了会让
			// 「为什么这台设备消失了」在详情页无法解释（只增字段，老调用方忽略）。
			ExpiresAt:     it.ExpiresAt,
			IdleExpiresAt: it.IdleExpiresAt,
			Current:       false, // 后台视角没有「本机」概念
		})
	}
	passkeys, err := s.ListPasskeys(uid, 0)
	if err != nil {
		return nil, err
	}
	detail.Passkeys = passkeys
	// 封禁清单（W2）：详情页要能一眼看出「这个账号还能不能进、为什么」
	bans, err := s.AdminUserBans(uid)
	if err != nil {
		return nil, err
	}
	detail.Bans = bans
	return detail, nil
}

// AdminUserBans 列一个用户的生效封禁（恒非 nil 数组）。读到过期的限时行按
// denyIfBanned 同款口径**惰性删**——判定与展示不会对同一行各说各话。
func (s *Service) AdminUserBans(uid int64) ([]BanInfo, error) {
	out := make([]BanInfo, 0, 2)
	rows, err := s.pool.QueryContext(db.QueryCtx(),
		"SELECT app, until_ms, reason FROM user_bans WHERE uid = ?", uid)
	if err != nil {
		return nil, fmt.Errorf("查封禁: %w", err)
	}
	defer func() { _ = rows.Close() }()
	now := time.Now().UnixMilli()
	var stale []string
	for rows.Next() {
		var b BanInfo
		if err := rows.Scan(&b.App, &b.Until, &b.Reason); err != nil {
			return nil, fmt.Errorf("读封禁行: %w", err)
		}
		if b.Until > 0 && now > b.Until {
			stale = append(stale, b.App) // 先记下，rows 读完再删（别占着连接等另一条连接）
			continue
		}
		out = append(out, b)
	}
	if err := rows.Err(); err != nil {
		return nil, fmt.Errorf("遍历封禁行: %w", err)
	}
	_ = rows.Close()
	for _, app := range stale {
		if _, derr := s.pool.ExecContext(db.QueryCtx(),
			"DELETE FROM user_bans WHERE uid = ? AND app = ?", uid, app); derr != nil {
			slog.Warn("清理过期封禁行失败（不进列表即可）", "uid", uid, "app", app, "err", derr)
		}
	}
	return out, nil
}

// AdminSetRole 是**平台级角色**的调整入口（POST /admin/users/{uid}/role）：
// 只接受 user | super 两值。role=admin（项目管理员）是**按项目授权的派生状态**
// （admin_scopes 至少一行 + role=admin），归属「项目访问」页，不在这里设置：
//
//	授予项目 → AdminSetScope 在同一事务里把 role 提为 admin；
//	回收最后一个项目 → 自动降回 user。
//
// 这样就不存在「用户在用户页被设成项目管理员、却没有任何项目」的无效状态
// （零 scope 的 role=admin 既进不了用户目录，也没有任何项目数据）。授权规则 =
// W2 的「只能授予低于自己」再加根 su 收口：
//
//	只有根 su（RootSuperEmail，钉死 uid）能把任何人设为 / 取消 super；
//	其余 su 不能调整 super；
//	app-admin（role=admin）无任何角色修改权——路由层 requireSuper 挡在业务之前。
//
// 既有守卫全部保留：① 不能改自己的角色（一次误操作就可能把所有人锁在门外）；
// ② 降级最后一个 super 拒绝（库里一个 super 都不剩，授予/回收/配置从此无人能做）；
// ③ 目标不存在 404；④ 已是目标角色则幂等返回、不写库。降回 user 时清掉
// admin_scopes 行，防止残留授权在下次提权时意外复活。
//
// 审计沿用两个现状事件名：涉及 super 的调整（设为或取消 super）落
// admin.role.change，其余落 admin.user.role_change——审计下拉与既有取证口径不变。
func (s *Service) AdminSetRole(actor Caller, targetUID int64, role string) (err error) {
	action := AuditAdminRole
	defer func() {
		s.Audit(AuditEvent{
			Action: action, OK: err == nil, ActorUID: uidPtr(actor.UID),
			ActorEmail: maskEmail(actor.Email), TargetUID: uidPtr(targetUID), Meta: actor.Meta,
			Detail: withDenyReason(map[string]string{"role": role}, err),
		})
	}()
	if role == adminRoleAdmin {
		return badRequest("项目管理员由「项目访问」页按项目授权，不能在这里直接设置")
	}
	if role != adminRoleUser && role != adminRoleSuper {
		return badRequest("角色只能是 user 或 super，请重新选择后重试")
	}
	// 业务层二次收口（路由 requireSuper 之外）：角色调整只属于平台管理员。
	// 角色每请求现查——撤掉 super 后下一次调用当场失效，不留进程内缓存窗口。
	var actorRole string
	if err := s.pool.QueryRowContext(db.QueryCtx(),
		"SELECT role FROM users WHERE id = ?", actor.UID).Scan(&actorRole); err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			return unauthorized("登录已过期，请重新登录")
		}
		return fmt.Errorf("查操作者角色: %w", err)
	}
	if !IsSuperRole(actorRole) {
		return permissionDenied("只有平台管理员可以调整角色，请联系平台管理员操作")
	}
	if targetUID == actor.UID {
		return badRequest("不能修改自己的角色，请让另一位平台管理员操作")
	}
	var current string
	scanErr := s.pool.QueryRowContext(db.QueryCtx(),
		"SELECT role FROM users WHERE id = ?", targetUID).Scan(&current)
	if errors.Is(scanErr, sql.ErrNoRows) {
		return &HTTPError{Code: 404, Message: "该用户不存在，请刷新用户列表后重试"}
	}
	if scanErr != nil {
		return fmt.Errorf("查目标用户: %w", scanErr)
	}
	// 项目管理员只能从「项目访问」页回收：在用户页直接降 user 会绕过
	// admin_scopes 的清理口径（以及那页的「回收后自动降级」语义）。
	if current == adminRoleAdmin && role == adminRoleUser {
		// 正常路径归项目页（回收最后一个授权时自动降级）。唯一例外是历史遗留的
		// 「零项目管理员」——项目页没有可回收的行，必须给一条修复出口。
		var scopes int
		if err := s.pool.QueryRowContext(db.QueryCtx(),
			"SELECT COUNT(*) FROM admin_scopes WHERE uid = ?", targetUID).Scan(&scopes); err != nil {
			return fmt.Errorf("数项目授权: %w", err)
		}
		if scopes > 0 {
			return badRequest("该用户是项目管理员，请到「项目访问」页回收其全部项目授权，系统会自动降为普通用户")
		}
	}
	// super 的授予与回收收进根 su：涉 super 的调整（无论升降）非根 su 一律 403，
	// 且审计落到 admin.role.change 这个「平台角色调整」事件上。
	// 判定本身是纯函数 roleAssignAllowed（能力矩阵逐格测试）。
	if role == adminRoleSuper || IsSuperRole(current) {
		action = AuditRoleChange
	}
	if err := roleAssignAllowed(actorRole, s.isRootSuper(actor), current, role); err != nil {
		return err
	}
	if current == role {
		return nil // 幂等：已是目标角色，不写不报错
	}
	if IsSuperRole(current) && role != adminRoleSuper {
		var supers int
		if err := s.pool.QueryRowContext(db.QueryCtx(),
			"SELECT COUNT(*) FROM users WHERE role = ?", adminRoleSuper).Scan(&supers); err != nil {
			return fmt.Errorf("数平台管理员: %w", err)
		}
		if supers <= 1 {
			return badRequest("不能降级最后一个平台管理员，之后将无人能管理本服务")
		}
	}
	if _, err := s.pool.ExecContext(db.QueryCtx(),
		"UPDATE users SET role = ? WHERE id = ?", role, targetUID); err != nil {
		return fmt.Errorf("改角色: %w", err)
	}
	// 任何非项目管理员的目标都不该留着 admin_scopes：
	//   - 降回 user：残留行会在下次提权时把旧项目权限意外带回来；
	//   - 升为 super：平台权限覆盖全部项目，旧行同样是下次降级时的复活隐患。
	if role != adminRoleAdmin {
		if _, err := s.pool.ExecContext(db.QueryCtx(),
			"DELETE FROM admin_scopes WHERE uid = ?", targetUID); err != nil {
			return fmt.Errorf("清项目授权: %w", err)
		}
	}
	return nil
}

// isRootSuper 判定操作者是不是根 su（W7-2：**按 uid 判定**）。
//
// uid 在启动时由 resolveRootSuper 解析缓存：root 换绑邮箱不再失权。缓存为空时
// 惰性补解析一次（测试先建服务后建号、首装后补号）；仍解析不出就 fail closed，
// 不再按邮箱字符串放行（否则「注册兜底邮箱」就是一条提权路径）。
func (s *Service) isRootSuper(actor Caller) bool {
	if s.rootUID.Load() == 0 {
		s.resolveRootSuper()
	}
	if root := s.rootUID.Load(); root != 0 {
		return actor.UID == root
	}
	// 解析失败 = fail closed：不再按邮箱/常量 uid 放行。邮箱兜底只发生在
	// resolveRootSuper 内部（且要求该行 role=super），避免「有人注册了兜底邮箱
	// 就自动变成根」的提权路径。
	return false
}

// isRootAccount 判定**目标账号**是不是根 su（W1/W2 的收口）：目标 uid 命中缓存的
// 根 uid 即根（换绑邮箱后仍算）。
//
// 保护侧必须 **fail closed = 当作根**：`resolveRootSuper` 失败（DB 抖动、兜底邮箱
// 尚未入库）时返回 false 等于「根账号不再受保护」，任何非根 su 都能在那一刻重置
// 根的口令/邮箱——那是提权面，不是降级。所以保留号 RootUID 先直接判真，再看缓存。
// 这个方向只会多拦/多标，不会多授权：`isRootAccount` 只用于「目标保护」与展示位，
// 授权侧一律走 `isRootSuper`（那里解析失败仍然是 false，不放行）。
func (s *Service) isRootAccount(uid int64) bool {
	if uid == RootUID {
		return true
	}
	if s.rootUID.Load() == 0 {
		s.resolveRootSuper()
	}
	if root := s.rootUID.Load(); root != 0 {
		return uid == root
	}
	return false
}

// IsRootUID 是对外（路由层 /web/session 的 isRoot 位）的根判定：与 isRootSuper 的
// 模型同源——一律读 resolveRootSuper 的缓存，不在 UI 层再抄一份 uid。
func (s *Service) IsRootUID(uid int64) bool { return s.isRootAccount(uid) }

// resolveRootSuper 解析根身份并缓存（NewService 启动时跑一次，isRootSuper 惰性补跑）。
//
// 顺序钉死：**先按 RootUID 查行**（权威锚点，换绑邮箱不失权），查无此 uid 才按
// RootSuperEmail 兜底（空库首启 / 测试先建服务后建号 / 历史部署）；两条都查不到
// 才视为解析失败并打 Error 日志。读写走 atomic：惰性补解析可能来自并发请求。
func (s *Service) resolveRootSuper() {
	var id int64
	// 两个条件都必需：身份锚点（uid）且 role=super。只有 uid 行但 role 被改成
	// user/admin 的账号不是根——根权限不能靠「占着这个 id」复活。
	err := s.pool.QueryRowContext(db.QueryCtx(),
		"SELECT id FROM users WHERE id = ? AND role = ?", RootUID, adminRoleSuper).Scan(&id)
	if err == nil {
		s.rootUID.Store(id)
		return
	}
	if !errors.Is(err, sql.ErrNoRows) {
		slog.Error("按 RootUID 解析根管理员失败，尝试邮箱兜底", "uid", RootUID, "err", err)
	}
	err = s.pool.QueryRowContext(db.QueryCtx(),
		"SELECT id FROM users WHERE email = ? AND role = ?",
		normalizeEmail(RootSuperEmail), adminRoleSuper).Scan(&id)
	if errors.Is(err, sql.ErrNoRows) {
		// 空库首启 / 测试先建服务后建号：回退态，直到根账号入库后的下一次判定补上
		slog.Error("根管理员账号未入库，root 判定 fail closed（尚无根）",
			"uid", RootUID, "email", RootSuperEmail)
		return
	}
	if err != nil {
		slog.Error("解析根管理员 uid 失败，root 判定 fail closed", "err", err)
		return
	}
	s.rootUID.Store(id)
}

// ---- 会话总览 ----

// adminSessionWhere 是会话列表 / 聚合共用的筛选条件（**同一份**，避免两处口径
// 漂移：列表有行但聚合少算，管理员会以为汇总坏了）。参数全占位符。
func adminSessionWhere(uid int64, apps []string, query, ipFilter string) (string, []any) {
	cond := " WHERE s.revoked_at IS NULL"
	args := []any{}
	if uid > 0 {
		cond += " AND s.user_id = ?"
		args = append(args, uid)
	}
	if len(apps) > 0 {
		cond += " AND s.app IN (" + placeholders(len(apps)) + ")"
		for _, a := range apps {
			args = append(args, a)
		}
	}
	// IP 过滤：前缀匹配（IPv4/IPv6 都可能只记得一段），参数走占位符，无注入面
	if ip := strings.TrimSpace(ipFilter); ip != "" {
		cond += " AND s.ip LIKE ?"
		args = append(args, "%"+ip+"%")
	}
	if q := strings.TrimSpace(query); q != "" {
		// 与 AdminSearchUsers 同款全串校验：带字母的片段回落邮箱 LIKE，
		// 不被 Sscan 按前缀解成 uid（"123abc" 不该命中 uid=123）
		if _, err := strconv.ParseInt(q, 10, 64); err == nil {
			cond += " AND s.user_id = ?"
			args = append(args, q)
		} else {
			cond += " AND u.email LIKE ?"
			args = append(args, "%"+q+"%")
		}
	}
	return cond, args
}

// SessionAggregate 是会话总览的一个汇总桶（app 或地区）：name + count。
// JSON 字段名按前端现有命名风格（小驼峰）；数组恒非 nil。
type SessionAggregate struct {
	Name  string `json:"name"`
	Count int    `json:"count"`
}

// AdminSessionAggregates 回当前筛选条件下的 app / 地区汇总（契约缺口 #3）。
// 与列表吃**同一套** adminSessionWhere：筛选变了汇总跟着变，不会各说各话。
// 地区由离线库现算（不外发 IP）；算不出地区的行不进展汇总（空值不渲染口径），
// 只由 app 汇总覆盖，避免出现「未知地区」这种比不显示更糟的桶。
func (s *Service) AdminSessionAggregates(uid int64, apps []string, query, ipFilter string) ([]SessionAggregate, []SessionAggregate, error) {
	cond, args := adminSessionWhere(uid, apps, query, ipFilter)
	from := " FROM sessions s JOIN users u ON u.id = s.user_id" + cond
	appAgg := make([]SessionAggregate, 0, len(apps)+2)
	rows, err := s.pool.QueryContext(db.QueryCtx(),
		"SELECT s.app, COUNT(*)"+from+" GROUP BY s.app ORDER BY COUNT(*) DESC, s.app", args...)
	if err != nil {
		return nil, nil, fmt.Errorf("聚合会话 app: %w", err)
	}
	for rows.Next() {
		var a SessionAggregate
		if err := rows.Scan(&a.Name, &a.Count); err != nil {
			_ = rows.Close()
			return nil, nil, fmt.Errorf("读会话 app 聚合: %w", err)
		}
		appAgg = append(appAgg, a)
	}
	if err := rows.Err(); err != nil {
		_ = rows.Close()
		return nil, nil, fmt.Errorf("遍历会话 app 聚合: %w", err)
	}
	_ = rows.Close()

	// 按 IP 分组在 SQL 里做（去重后再过 GeoIP，避免同一地区被逐行重复解析）；
	// 5000 个不同 IP 的上限只防病态数据，正常单用户设备数远小于它。
	ipRows, err := s.pool.QueryContext(db.QueryCtx(),
		"SELECT s.ip, COUNT(*)"+from+" GROUP BY s.ip ORDER BY COUNT(*) DESC LIMIT 5000", args...)
	if err != nil {
		return nil, nil, fmt.Errorf("聚合会话地区: %w", err)
	}
	byRegion := map[string]int{}
	for ipRows.Next() {
		var ip string
		var n int
		if err := ipRows.Scan(&ip, &n); err != nil {
			_ = ipRows.Close()
			return nil, nil, fmt.Errorf("读会话 IP 聚合: %w", err)
		}
		if region := geoip.Region(ip); region != "" {
			byRegion[region] += n
		}
	}
	if err := ipRows.Err(); err != nil {
		_ = ipRows.Close()
		return nil, nil, fmt.Errorf("遍历会话 IP 聚合: %w", err)
	}
	_ = ipRows.Close()
	regionAgg := make([]SessionAggregate, 0, len(byRegion))
	for name, count := range byRegion {
		regionAgg = append(regionAgg, SessionAggregate{Name: name, Count: count})
	}
	sort.Slice(regionAgg, func(i, j int) bool {
		if regionAgg[i].Count != regionAgg[j].Count {
			return regionAgg[i].Count > regionAgg[j].Count
		}
		return regionAgg[i].Name < regionAgg[j].Name
	})
	return appAgg, regionAgg, nil
}

// AdminListSessions 列活跃会话；uid > 0 时只看该用户；apps 非空时只回这些
// app 的行（app-admin 的数据边界——sessions.app 列天然承载归属，过滤成本一次
// 条件而已），空 = 不限（super 的全量视图）。展示的 device 与 ListSessions 同源：
// 读取时按 user_agent 现算（shortDevice），device 列快照不参与展示。
//
// query 是搜索框的**服务端**口径（A4#3）：纯数字按 uid 精确匹配，其余按邮箱片段
// LIKE，与 AdminSearchUsers 同一套分流——在前端拿到的本页数据上本地过滤会漏掉
// 本页之外的用户。total 是同条件下的会话条数（分页按会话 offset 走），totalUsers
// 是同条件下去重后的用户数（会话总览的表格一行一位用户，页码文案按用户数说）。
func (s *Service) AdminListSessions(uid int64, apps []string, query, ipFilter string, limit, offset int) ([]AdminSession, int, int, error) {
	limit, offset = clampPage(limit, offset)
	cond, args := adminSessionWhere(uid, apps, query, ipFilter)
	// count 与 list 必须吃同一个 from：query 的邮箱条件在 users 侧，少了 join 数不对。
	// user_profile 是 LEFT JOIN（无档案行的账号照样出现在会话总览），主键一对一
	// 不改变行数——两个 COUNT 的口径不受影响。
	from := " FROM sessions s JOIN users u ON u.id = s.user_id" +
		" LEFT JOIN user_profile p ON p.user_id = s.user_id" + cond
	var total, totalUsers int
	if err := s.pool.QueryRowContext(db.QueryCtx(),
		"SELECT COUNT(*)"+from, args...).Scan(&total); err != nil {
		return nil, 0, 0, fmt.Errorf("数会话: %w", err)
	}
	if err := s.pool.QueryRowContext(db.QueryCtx(),
		"SELECT COUNT(DISTINCT s.user_id)"+from, args...).Scan(&totalUsers); err != nil {
		return nil, 0, 0, fmt.Errorf("数会话用户: %w", err)
	}
	listArgs := append(append([]any{}, args...), limit, offset)
	rows, err := s.pool.QueryContext(db.QueryCtx(),
		"SELECT s.id, s.user_id, u.email, s.app, s.user_agent, s.ip, s.created_at, s.last_seen_at,"+
			" s.absolute_expires_at, (s.web_token_hash IS NOT NULL),"+
			" COALESCE(p.nickname, ''), COALESCE(p.avatar_color, 0)"+
			from+" ORDER BY s.last_seen_at DESC, s.id DESC LIMIT ? OFFSET ?", listArgs...)
	if err != nil {
		return nil, 0, 0, fmt.Errorf("查会话: %w", err)
	}
	defer func() { _ = rows.Close() }()
	out := make([]AdminSession, 0, limit)
	for rows.Next() {
		var it AdminSession
		var id, absExp int64
		var ua string
		var isWeb bool
		if err := rows.Scan(&id, &it.UID, &it.Email, &it.App, &ua, &it.IP,
			&it.CreatedAt, &it.LastSeenAt, &absExp, &isWeb, &it.Nickname, &it.AvatarColor); err != nil {
			return nil, 0, 0, fmt.Errorf("读会话行: %w", err)
		}
		it.ID = strconv.FormatInt(id, 10)
		it.Device = shortDevice(ua)
		it.IPRegion = geoip.Region(it.IP)
		it.ExpiresAt = sessionAbsoluteExpiry(it.CreatedAt, absExp)
		it.IdleExpiresAt = sessionIdleExpiry(it.LastSeenAt, isWeb)
		out = append(out, it)
	}
	if err := rows.Err(); err != nil {
		return nil, 0, 0, fmt.Errorf("遍历会话: %w", err)
	}
	return out, total, totalUsers, nil
}

// AdminRevokeSession 吊销**任意**会话（幂等：不存在的 id 也回成功——管理员点两下
// 不该看到 404）。owner 只为了审计里能带 target_uid。
//
// apps 非空时是 app-admin 的收权边界：目标会话的 app 不在授权清单内一律 403
// （不能踢别的 app 的会话）；空 = 不限（super）。越界尝试照记审计（fail）。
func (s *Service) AdminRevokeSession(actor Caller, sid int64, apps []string) (err error) {
	var owner sql.NullInt64
	var sessApp string
	appErr := s.pool.QueryRowContext(db.QueryCtx(),
		"SELECT user_id, app FROM sessions WHERE id = ?", sid).Scan(&owner, &sessApp)
	defer func() {
		s.Audit(AuditEvent{
			Action: AuditAdminSession, OK: err == nil, ActorUID: uidPtr(actor.UID),
			ActorEmail: maskEmail(actor.Email), TargetUID: uidPtr(owner.Int64), Meta: actor.Meta,
			Detail: withDenyReason(map[string]string{"session": fmt.Sprint(sid)}, err),
		})
	}()
	// 查无此行（含 appErr=ErrNoRows）维持幂等成功语义：不存在的会话没有可越界的
	// app，下面的 UPDATE 也是 0 行命中
	if appErr == nil && len(apps) > 0 && !containsStr(apps, sessApp) {
		err = permissionDenied("没有该项目的管理权限，请联系平台管理员开通")
		return err
	}
	if _, err = s.pool.ExecContext(db.QueryCtx(),
		"UPDATE sessions SET revoked_at = ? WHERE id = ?", time.Now().UnixMilli(), sid); err != nil {
		return fmt.Errorf("吊销会话: %w", err)
	}
	return nil
}

// AdminRevokeUserSessions 吊销某个用户的全部会话（ASVS 7.4.5：出事就把人踢干净）。
// 只动会话层：每个 token 都带 sid，行被吊销即当场失效，不必碰 token_version。
func (s *Service) AdminRevokeUserSessions(actor Caller, targetUID int64) (err error) {
	defer func() {
		s.Audit(AuditEvent{
			Action: AuditAdminUserKick, OK: err == nil, ActorUID: uidPtr(actor.UID),
			ActorEmail: maskEmail(actor.Email), TargetUID: uidPtr(targetUID), Meta: actor.Meta,
			Detail: withDenyReason(nil, err),
		})
	}()
	// 与封禁/重置口令/换邮箱同一条收口：目标必须存在，且根账号只认根管理员。
	// 少了这一道，非根 su 能把根账号的全部设备踢下线（对破窗账号的定向 DoS），
	// 也不符合「只有根能操作该账号」的既有口径。
	if _, err = s.adminTarget(actor, targetUID); err != nil {
		return err
	}
	if err = revokeUserSessions(db.QueryCtx(), s.pool, targetUID, 0, nil); err != nil {
		return err
	}
	s.RevokeAllTrustedDevices(targetUID)
	return nil
}

// ---- 配置中心 ----

// adminConfigPrefixes 是配置中心的白名单前缀（规格 A2.5 逐字）。
// 非白名单键一律 404：后台不该变成「能改库里任意键」的口子。
// fcm* 前缀已随 FCM 凭据退出分发端点一并移除（见 cmd/server/config.go 头注释）：
// 库里的 fcm_* 旧键不再出现在配置中心，也不可再编辑。
var adminConfigPrefixes = []string{"mail_", "hook_", "llm_", "ai_", "audit_", "search_"}

// isSecretConfigKey 判定「只显示末 4 位」的键。
//
// 只认**后缀**（_secret / _token / _pass / _password / _key / _apikey / _credential），
// 不做子串匹配：`password_breach_check` 是开关、值只有 0/1，按子串会被误判成凭据，
// 于是后台既不回显值（永远显示默认开）、也把它当 secret 掩码——「设为关却恒开」
// 就是这么来的。开关键另外显式排除，语义上永远不是凭据。
func isSecretConfigKey(key string) bool {
	if configBoolKeys[key] {
		return false
	}
	lower := strings.ToLower(key)
	for _, suffix := range []string{"_secret", "_token", "_pass", "_password", "_key", "_apikey", "_credential"} {
		if strings.HasSuffix(lower, suffix) {
			return true
		}
	}
	return false
}

// adminConfigExactKeys 是前缀之外的白名单精确键（安全开关类 + 推送令牌）。
var adminConfigExactKeys = map[string]bool{
	"allow_self_register":     true,
	"password_breach_check":   true,
	"risk_new_ip_mfa":         true,
	"audit_retention_days":    true,
	"webauthn_opaque_origins": true,
	"push_admin_token":        true,
}

func allowedConfigKey(key string) bool {
	if adminConfigExactKeys[key] {
		return true
	}
	for _, prefix := range adminConfigPrefixes {
		if strings.HasPrefix(key, prefix) {
			return true
		}
	}
	return false
}

// AdminListConfig 列白名单配置：读**库里现值**（不走 config.Store 的 10 秒缓存，
// 否则刚写的值读回旧的，管理员会以为没保存）。
func (s *Service) AdminListConfig() ([]ConfigItem, error) {
	rows, err := s.pool.QueryContext(db.QueryCtx(),
		"SELECT `key`, `value` FROM app_config ORDER BY `key`")
	if err != nil {
		return nil, fmt.Errorf("查配置: %w", err)
	}
	defer func() { _ = rows.Close() }()
	out := make([]ConfigItem, 0, 32)
	for rows.Next() {
		var key, value string
		if err := rows.Scan(&key, &value); err != nil {
			return nil, fmt.Errorf("读配置行: %w", err)
		}
		if !allowedConfigKey(key) {
			continue
		}
		item := ConfigItem{Key: key, Secret: isSecretConfigKey(key), Configured: strings.TrimSpace(value) != ""}
		if item.Secret {
			// 只回末 4 位：够管理员辨认「配的是哪把钥匙」，凑不出原值
			trimmed := strings.TrimSpace(value)
			if len(trimmed) >= 4 {
				item.Hint = trimmed[len(trimmed)-4:]
			}
		} else if item.Configured {
			item.Value = value
		}
		out = append(out, item)
	}
	if err := rows.Err(); err != nil {
		return nil, fmt.Errorf("遍历配置: %w", err)
	}
	return out, nil
}

// adminMaxConfigKeyLen 是配置键的长度上限：app_config.key 是 VARCHAR(64)，
// 超长会被 MySQL 截断落库（写进去的键与请求的键不是同一个），在入口就拒。
const adminMaxConfigKeyLen = 64

// configKeyCharset 限定配置键字符集：字母数字与下划线。键会出现在日志、审计
// detail 与后台页面里，放开点/横线/空白/非 ASCII 只会养出一堆「看着像注入面」
// 的脏键（现有键 mail_*/hook_*/llm_*/ai_* 全部合规）。
var configKeyCharset = regexp.MustCompile(`^[A-Za-z0-9_]+$`)

// aiUsageMergedAtKey 是合并标记键：由一次性 AI 用量合并迁移写入（迁移已完成，
// 脚本已移除），**是防全站 AI 计数翻倍的唯一护栏**（见仓 AGENTS）。配置中心对它只读。
const aiUsageMergedAtKey = "ai_usage_merged_at"

// AdminSetConfig 写一个白名单键：空串 = 删键（「清空提交=不改、单独清除按钮」
// 是前端约定，服务端只认「value 为空即清除」这一条）。审计只记 key 与旧值是否
// 已配置——**值本身永远不进审计表**。
//
// 三道写入闸（m6/m7）：① key ≤64 字符且只含 [A-Za-z0-9_]；② ai_* 键的值必须是
// 正整数（四档限额按非正整数解析会静默回默认值，写错的管理员会以为改生效了）；
// ③ ai_usage_merged_at 只读——删掉它再跑迁移脚本会把全站 AI 计数翻倍。
func (s *Service) AdminSetConfig(actor Caller, key, value string) (err error) {
	var before bool
	defer func() {
		s.Audit(AuditEvent{
			Action: AuditAdminConfig, OK: err == nil, ActorUID: uidPtr(actor.UID),
			ActorEmail: maskEmail(actor.Email), Meta: actor.Meta,
			Detail: map[string]string{
				"key":              key,
				"configuredBefore": boolWord(before),
			},
		})
	}()
	if len(key) == 0 || len(key) > adminMaxConfigKeyLen || !configKeyCharset.MatchString(key) {
		return badRequest(fmt.Sprintf("配置键格式不正确：仅限字母、数字、下划线，最长 %d 字符", adminMaxConfigKeyLen))
	}
	if key == aiUsageMergedAtKey {
		return badRequest("此键由迁移脚本写入，不可在后台编辑，请勿重复执行迁移脚本")
	}
	if !allowedConfigKey(key) {
		return &HTTPError{Code: 404, Message: "该配置键不在可编辑范围内，请确认键名后重试"}
	}
	if len(value) > adminMaxConfigValue {
		return badRequest(fmt.Sprintf("配置值过长（最多 %d 字节），请精简后重试", adminMaxConfigValue))
	}
	// 类型化配置：开关/项目名单/数字/Android origin 在写入前归一化并校验，
	// 避免「手填 1/0/on/yes」「项目名拼错」这类脏值只在运行时静默失效。
	value, err = normalizeConfigValue(key, value)
	if err != nil {
		return err
	}
	// 先读旧态（给审计用），失败不挡写入
	var old string
	if err := s.pool.QueryRowContext(db.QueryCtx(),
		"SELECT `value` FROM app_config WHERE `key` = ?", key).Scan(&old); err == nil {
		before = strings.TrimSpace(old) != ""
	}

	ctx := db.QueryCtx()
	if strings.TrimSpace(value) == "" {
		if _, err = s.pool.ExecContext(ctx, "DELETE FROM app_config WHERE `key` = ?", key); err != nil {
			return fmt.Errorf("清除配置: %w", err)
		}
		return nil
	}
	// 非 secret 键不允许写进「看起来像凭据」的值…… 不做这条：同一个键在不同
	// 部署里含义不同，服务端只管遮蔽与白名单，语义判断留给管理员自己。
	if _, err = s.pool.ExecContext(ctx,
		"INSERT INTO app_config (`key`, `value`) VALUES (?,?) ON DUPLICATE KEY UPDATE `value` = VALUES(`value`)",
		key, value); err != nil {
		return fmt.Errorf("写配置: %w", err)
	}
	return nil
}

// 类型化配置键（与前端配置中心的控件一一对应）。服务端仍做最终校验：
// 前端控件只是便利，不能把非法值写进 app_config。
var (
	configBoolKeys = map[string]bool{
		"allow_self_register":   true,
		"password_breach_check": true,
		"risk_new_ip_mfa":       true,
		"search_enabled":        true,
	}
	configNumberRanges = map[string][2]int{
		"mail_smtp_port":         {1, 65535},
		"ai_rate_per_minute":     {1, 1000000},
		"ai_concurrency":         {1, 1000},
		"ai_concurrency_global":  {1, 1000},
		"ai_daily_per_user":      {1, 100000000},
		"ai_daily_global":        {1, 100000000},
		"search_timeout_ms":      {200, 10000},
		"search_cache_ttl_hours": {1, 8760},
		"search_max_results":     {1, 5},
		"search_rate_per_minute": {1, 100000},
		"search_concurrency":     {1, 1000},
		"search_daily_per_user":  {1, 100000000},
		"search_daily_global":    {1, 100000000},
		"audit_retention_days":   {7, 365},
	}
)

// normalizeConfigValue 把表单/手填值归一到该键的规范形态：
//
//	开关：1/0/on/off/true/false/yes/no → "1"/"0"
//	项目名单：逗号或空白分隔 → 白名单校验 → 去重后逗号串
//	数字：整数 + 区间校验 → 十进制串
//	Android origin：逗号/换行分隔 → 前缀校验 → 最多 8 条
//
// 空值保持空（调用方按「删除该键」处理）；未知键原样返回（text/secret）。
func normalizeConfigValue(key, raw string) (string, error) {
	v := strings.TrimSpace(raw)
	if v == "" {
		return "", nil
	}
	if configBoolKeys[key] {
		switch strings.ToLower(v) {
		case "1", "on", "true", "yes":
			return "1", nil
		case "0", "off", "false", "no":
			return "0", nil
		}
		return "", badRequest("这是开关配置，只能填 1（开启）或 0（关闭）")
	}
	if key == "webauthn_opaque_origins" {
		parts := strings.FieldsFunc(v, func(r rune) bool {
			return r == ',' || r == '\n' || r == '\t' || r == '\r'
		})
		if len(parts) > 8 {
			return "", badRequest("Android origin 最多 8 条，请精简后重试")
		}
		for i, p := range parts {
			if !strings.HasPrefix(p, "android:apk-key-hash:") || len(p) <= len("android:apk-key-hash:") {
				return "", badRequest("Android origin 格式应为 android:apk-key-hash:<签名指纹>，请检查第 " + strconv.Itoa(i+1) + " 条")
			}
		}
		return strings.Join(parts, ","), nil
	}
	if rng, ok := configNumberRanges[key]; ok {
		n, err := strconv.Atoi(v)
		if err != nil || n < rng[0] || n > rng[1] {
			return "", badRequest(fmt.Sprintf("该配置必须是 %d~%d 之间的整数，请修改后重试", rng[0], rng[1]))
		}
		return strconv.Itoa(n), nil
	}
	return v, nil
}

// ---- AI 用量看板 ----

// aiQuotaKeys 是四档限额的配置键与默认值（与 calorie 侧 quota.go 逐字一致——
// 迁入 auth 后零改表零改名）。
var aiQuotaKeys = []struct {
	key string
	def int
}{
	{"ai_rate_per_minute", 20},
	{"ai_concurrency", 8},
	{"ai_daily_per_user", 500},
	{"ai_daily_global", 5000},
}

// clampAIDays 把看板的窗口天数收进合法区间：默认 30 天，上限 90（更大的窗口
// 也只是全表扫，给前端一个能预期的量）。
func clampAIDays(days int) int {
	if days <= 0 {
		return 30
	}
	if days > 90 {
		return 90
	}
	return days
}

// aiUsageDayTotals 把按天的 map 铺成**升序、补零**的整窗序列。
func aiUsageDayTotals(days int, now time.Time, perDay map[string]int) []AIUsageDayTotal {
	out := make([]AIUsageDayTotal, 0, days)
	for i := days - 1; i >= 0; i-- {
		date := now.AddDate(0, 0, -i).Format("2006-01-02")
		out = append(out, AIUsageDayTotal{Date: date, Count: perDay[date]})
	}
	return out
}

// aiLimitValues 是四档限额的现值与「走默认值的档数」：任一键缺失或写成非正整数
// 都按默认计一档——看板要能一眼看出「限额还有几档没配」。
type aiLimitValues struct {
	dailyPerUser int
	dailyGlobal  int
	defaultsUsed int
}

func (s *Service) aiLimitValues() (aiLimitValues, error) {
	out := aiLimitValues{}
	values := map[string]string{}
	rows, err := s.pool.QueryContext(db.QueryCtx(),
		"SELECT `key`, `value` FROM app_config WHERE `key` IN (?,?,?,?)",
		aiQuotaKeys[0].key, aiQuotaKeys[1].key, aiQuotaKeys[2].key, aiQuotaKeys[3].key)
	if err != nil {
		return out, fmt.Errorf("查限额配置: %w", err)
	}
	for rows.Next() {
		var k, v string
		if err := rows.Scan(&k, &v); err != nil {
			_ = rows.Close()
			return out, fmt.Errorf("读限额配置: %w", err)
		}
		values[k] = v
	}
	_ = rows.Close()
	if err := rows.Err(); err != nil {
		return out, fmt.Errorf("遍历限额配置: %w", err)
	}
	for _, k := range aiQuotaKeys {
		raw, ok := values[k.key]
		v := k.def
		if !ok || strings.TrimSpace(raw) == "" {
			out.defaultsUsed++
		} else if parsed, err := parseIntConfig(raw); err == nil && parsed > 0 {
			v = parsed
		} else {
			// 配置写了个非数字：按默认计，这一档也算「没配」
			out.defaultsUsed++
		}
		switch k.key {
		case "ai_daily_per_user":
			out.dailyPerUser = v
		case "ai_daily_global":
			out.dailyGlobal = v
		}
	}
	return out, nil
}

// AdminAIUsage 聚合近 N 天的 AI 用量（GET /admin/ai-usage?days=N），口径见
// AIUsageOverview 的注释。表里没用量时回补零的整窗 days 与空 users——不做任何造数。
//
// apps 非空 = app-admin 视角。ai_usage **没有 app 维度**（列只有
// scope/subject/day/count，见 schema.sql），诚实可行的过滤口径是「subject 归属
// 该 app 的用户」：subject（uid 十进制串）∈ 在该 app 有会话行的用户集合。两点
// 如实声明：① sessions 行在注销后即删、死会话保留 30 天（cleanup.go），新近
// 才流失的用户可能短暂落出视图——现状数据结构下没有更准的归属源；②
// scope='global' 的行是全站跨 app 合计，属跨项目数据，对 app-admin 一律隐藏。
// 限额是全站配置，两档视角都显示（app-admin 的「限额视图」是需求明列的）。
func (s *Service) AdminAIUsage(days int, apps []string) (*AIUsageOverview, error) {
	days = clampAIDays(days)
	now := time.Now()
	today := now.Format("2006-01-02")
	yesterday := now.AddDate(0, 0, -1).Format("2006-01-02")
	since := now.AddDate(0, 0, -(days - 1)).Format("2006-01-02")

	cond := ""
	args := []any{since}
	if len(apps) > 0 {
		cond = " AND CAST(a.subject AS UNSIGNED) IN" +
			" (SELECT user_id FROM sessions WHERE app IN (" + placeholders(len(apps)) + "))"
		for _, a := range apps {
			args = append(args, a)
		}
	}
	rows, err := s.pool.QueryContext(db.QueryCtx(),
		"SELECT a.day, a.subject, a.`count`, u.email FROM ai_usage a"+
			" LEFT JOIN users u ON u.id = CAST(a.subject AS UNSIGNED)"+
			" WHERE a.scope = 'user' AND a.day >= ?"+cond+" ORDER BY a.day ASC", args...)
	if err != nil {
		return nil, fmt.Errorf("查用量: %w", err)
	}
	defer func() { _ = rows.Close() }()

	perDay := map[string]int{}
	perUser := map[int64]*AIUsageUserRow{}
	for rows.Next() {
		var day, subject string
		var count int
		var email sql.NullString
		if err := rows.Scan(&day, &subject, &count, &email); err != nil {
			return nil, fmt.Errorf("读用量行: %w", err)
		}
		uid, convErr := strconv.ParseInt(subject, 10, 64)
		if convErr != nil {
			continue // subject 不是 uid 的脏行不进 per-user（也不该存在）
		}
		perDay[day] += count
		row := perUser[uid]
		if row == nil {
			row = &AIUsageUserRow{UID: uid, Email: email.String}
			perUser[uid] = row
		}
		row.Range += count
		if day == today {
			row.Today += count
		}
	}
	if err := rows.Err(); err != nil {
		return nil, fmt.Errorf("遍历用量: %w", err)
	}

	limits, err := s.aiLimitValues()
	if err != nil {
		return nil, err
	}
	overview := &AIUsageOverview{
		Today:        perDay[today],
		Yesterday:    perDay[yesterday],
		DefaultsUsed: limits.defaultsUsed,
		Days:         aiUsageDayTotals(days, now, perDay),
		Users:        make([]AIUsageUserRow, 0, len(perUser)),
	}
	totalRange := 0
	for _, u := range perUser {
		totalRange += u.Range
		if u.Today > 0 {
			overview.ActiveToday++
		}
	}
	for _, u := range perUser {
		if totalRange > 0 {
			// share = 该用户区间用量 / 全部用户区间用量之和，留 4 位小数够排展示
			u.Share = math.Round(float64(u.Range)/float64(totalRange)*10000) / 10000
		}
		u.LimitToday = limits.dailyPerUser
		overview.Users = append(overview.Users, *u)
	}
	// users 按区间用量降序（同量再按今日、uid 定序，保证翻页/刷新稳定）
	sort.Slice(overview.Users, func(i, j int) bool {
		a, b := overview.Users[i], overview.Users[j]
		if a.Range != b.Range {
			return a.Range > b.Range
		}
		if a.Today != b.Today {
			return a.Today > b.Today
		}
		return a.UID < b.UID
	})

	// 全站行：限额闸比对的就是它；app-admin 视角藏起来（跨项目数据）
	if len(apps) == 0 {
		var used int
		if err := s.pool.QueryRowContext(db.QueryCtx(),
			"SELECT `count` FROM ai_usage WHERE scope = 'global' AND subject = '' AND day = ?",
			today).Scan(&used); err != nil && !errors.Is(err, sql.ErrNoRows) {
			return nil, fmt.Errorf("查全站当日用量: %w", err)
		}
		overview.Global = &AIUsageGlobal{Used: used, Limit: limits.dailyGlobal}
	}
	return overview, nil
}

// AdminAIUsageUser 钻取单个用户近 N 天的用量（GET /admin/ai-usage?days=N&uid=X）。
// apps 非空 = app-admin 视角：目标用户必须在授权项目的用户集内，否则与「查无此人」
// 同回 404——不给「这个 uid 存不存在 / 是谁的人」的存在性探针。
func (s *Service) AdminAIUsageUser(days int, apps []string, uid int64) (*AIUsageUserDetail, error) {
	days = clampAIDays(days)
	now := time.Now()
	today := now.Format("2006-01-02")

	// 身份 + 可见性一次问清：LEFT JOIN 顺带回邮箱，行缺失 = 不存在 / 不在范围内
	cond := ""
	args := []any{uid}
	if len(apps) > 0 {
		cond = " AND EXISTS (SELECT 1 FROM sessions s WHERE s.user_id = u.id AND s.app IN (" + placeholders(len(apps)) + "))"
		for _, a := range apps {
			args = append(args, a)
		}
	}
	var email sql.NullString
	err := s.pool.QueryRowContext(db.QueryCtx(),
		"SELECT u.email FROM users u WHERE u.id = ?"+cond, args...).Scan(&email)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, &HTTPError{Code: 404, Message: "该用户不存在，请刷新用户列表后重试"}
	}
	if err != nil {
		return nil, fmt.Errorf("查用户: %w", err)
	}

	rows, err := s.pool.QueryContext(db.QueryCtx(),
		"SELECT day, `count` FROM ai_usage WHERE scope = 'user' AND subject = ? AND day >= ? ORDER BY day ASC",
		strconv.FormatInt(uid, 10), now.AddDate(0, 0, -(days-1)).Format("2006-01-02"))
	if err != nil {
		return nil, fmt.Errorf("查用户用量: %w", err)
	}
	defer func() { _ = rows.Close() }()
	perDay := map[string]int{}
	for rows.Next() {
		var day string
		var count int
		if err := rows.Scan(&day, &count); err != nil {
			return nil, fmt.Errorf("读用户用量行: %w", err)
		}
		perDay[day] += count
	}
	if err := rows.Err(); err != nil {
		return nil, fmt.Errorf("遍历用户用量: %w", err)
	}

	limits, err := s.aiLimitValues()
	if err != nil {
		return nil, err
	}
	return &AIUsageUserDetail{
		UID:        uid,
		Email:      email.String,
		Today:      perDay[today],
		Days:       aiUsageDayTotals(days, now, perDay),
		LimitToday: limits.dailyPerUser,
	}, nil
}

// HasPassword 回账号是否设过密码（overview 页与后台详情共用一句判定：
// NULL 与空串都算「没密码」，那正是纯验证码并入账号的形态）。
func (s *Service) HasPassword(uid int64) (bool, error) {
	var pw sql.NullString
	err := s.pool.QueryRowContext(db.QueryCtx(),
		"SELECT password_hash FROM users WHERE id = ?", uid).Scan(&pw)
	if errors.Is(err, sql.ErrNoRows) {
		return false, unauthorized("登录已过期，请重新登录")
	}
	if err != nil {
		return false, fmt.Errorf("查密码状态: %w", err)
	}
	return pw.Valid && strings.TrimSpace(pw.String) != "", nil
}

// HasMFA 是管理后台「强制 MFA」的判定：绑了 TOTP 或至少一把 passkey。
func (s *Service) HasMFA(uid int64) (bool, error) {
	var totp, passkeys int
	if err := s.pool.QueryRowContext(db.QueryCtx(),
		"SELECT (SELECT COUNT(*) FROM totp_factors WHERE user_id = ? AND enabled = 1),"+
			"(SELECT COUNT(*) FROM passkeys WHERE user_id = ? AND rp_id = ?)",
		uid, uid, passkeyRPID).Scan(&totp, &passkeys); err != nil {
		return false, fmt.Errorf("查 MFA 状态: %w", err)
	}
	return totp > 0 || passkeys > 0, nil
}

// clampPage 把分页参数收到合法区间：页大小 1..adminMaxPage（默认 20），
// offset 不为负、上限挡住「无脑翻到底」。
func clampPage(limit, offset int) (int, int) {
	if limit <= 0 {
		limit = 20
	}
	if limit > adminMaxPage {
		limit = adminMaxPage
	}
	if offset < 0 || offset > AuditOffsetCap {
		offset = 0
	}
	return limit, offset
}

// parseIntConfig 解数字型配置（限额用），非正整数视为解析失败。
// strconv.ParseInt 全串校验——fmt.Sscan 会把 "12abc"、"1.5" 这类脏值按前缀
// 解成 12 / 1 放行，写错的配置就静默生效了。
func parseIntConfig(raw string) (int, error) {
	n, err := strconv.ParseInt(strings.TrimSpace(raw), 10, 64)
	if err != nil || n <= 0 || n > int64(math.MaxInt32) {
		return 0, fmt.Errorf("非正整数")
	}
	return int(n), nil
}

// boolWord 把布尔转成审计 detail 里的 "true"/"false"（detail 是 map[string]string，
// 混类型 map 会让序列化结果不可预期）。
func boolWord(b bool) string {
	if b {
		return "true"
	}
	return "false"
}
