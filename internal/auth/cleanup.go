package auth

import (
	"context"
	"database/sql"
	"log/slog"
	"time"

	"github.com/WXies-Team/Auth/internal/db"
)

// 保留期清理统一由 RunRetentionSweeper 每小时跑一轮：不再挂在发码路径上，
// 避免「没人发码就永不清理」与「发码请求串行跑多条全表 DELETE」两个问题。

// aiUsageRetention 是 ai_usage 行的保留期（n4）。管理后台看板只读近 30 天，
// 再久的行只剩「历史总量」的对账价值，90 天后即删——不删的话每天新增两层
// （user × global）行，这张无索引小表也会随年月无限长。
const aiUsageRetention = 90 * 24 * time.Hour

// CleanAIUsage 删掉超过保留期的 ai_usage 行（挂发码路径，与 CleanAuditLogs 同批）。
func (s *Service) CleanAIUsage() { cleanAIUsage(s.pool) }

func cleanAIUsage(pool *sql.DB) {
	// day 是 'YYYY-MM-DD' 的本地日期串，字典序即时间序，直接比大小；
	// user / global 两层同一天到期，一并清（看板 30 天窗口不受影响）。
	if _, err := pool.ExecContext(db.SlowCtx(),
		"DELETE FROM ai_usage WHERE day < ?", time.Now().Add(-aiUsageRetention).Format("2006-01-02")); err != nil {
		slog.Warn("清理过期 AI 用量行失败（下次发码再试）", "err", err)
	}
}

// sessionKeepAfterDeath 是死会话行的**额外**保留期（n6）：吊销或绝对过期满 30 天
// 才真删。行被吊销后就从用户设备页与管理台的列表里消失了（两处都只列
// revoked_at IS NULL），但「这台设备什么时候被踢的」近 30 天里仍要留着回看与排障。
const sessionKeepAfterDeath = 30 * 24 * time.Hour

// RunRetentionSweeper 是保留期清理的进程内后台循环（每小时一轮，启动先跑一遍）。
// 之前这些 DELETE 挂在「发码」路径上，纯密码登录的站点可能几天不发一封信，
// 三张表就按保留期删不掉；发码时又要串行跑全表 DELETE，把放大面压在要保护的
// 连接池上。现在统一由后台循环承担，请求路径只做业务写入。
func (s *Service) RunRetentionSweeper(ctx context.Context) {
	s.runRetentionOnce()
	ticker := time.NewTicker(time.Hour)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
			s.runRetentionOnce()
		}
	}
}

func (s *Service) runRetentionOnce() {
	// 过期验证码行：账号侧 10 分钟有效，留存窗口见 otpRetention。
	if _, err := s.pool.ExecContext(db.SlowCtx(),
		"DELETE FROM otp_codes WHERE created_at < ?",
		time.Now().Add(-otpRetention).UnixMilli()); err != nil {
		slog.Warn("清理过期验证码失败", "err", err)
	}
	cleanAuditLogs(s.pool)
	cleanAIUsage(s.pool)
	cleanDeadSessions(s.pool)
	cleanSearchCache(s.pool)
	cleanSearchUsage(s.pool)
}

// searchUsageRetention 与 ai_usage 同口径：看板只读近 30 天，90 天后删行。
const searchUsageRetention = 90 * 24 * time.Hour

// cleanSearchCache 删掉已过期的搜索缓存行。search_cache 没有过期清扫时只增不减，
// MEDIUMTEXT 的 response_json 会把库撑大。
func cleanSearchCache(pool *sql.DB) {
	if _, err := pool.ExecContext(db.SlowCtx(),
		"DELETE FROM search_cache WHERE expires_at < ?", time.Now().UnixMilli()); err != nil {
		slog.Warn("清理过期搜索缓存失败", "err", err)
	}
}

// cleanSearchUsage 删掉超过保留期的搜索用量行（scope=user/global 同批）。
func cleanSearchUsage(pool *sql.DB) {
	if _, err := pool.ExecContext(db.SlowCtx(),
		"DELETE FROM search_usage WHERE day < ?",
		time.Now().Add(-searchUsageRetention).Format("2006-01-02")); err != nil {
		slog.Warn("清理过期搜索用量失败", "err", err)
	}
}

// App（JWT）会话与 web 会话同表同行，判死口径也一致，不必分 app 两套：
// App 会话的绝对寿命是 JWT 的 90 天 TTL，web 会话的绝对超时同为 90 天（webAbsoluteTTL），
// 过了这个点任何凭据都验不过，行只剩僵尸。
// CleanDeadSessions 删掉死透的会话行（后台保留期循环的一环）。
func (s *Service) CleanDeadSessions() { cleanDeadSessions(s.pool) }

func cleanDeadSessions(pool *sql.DB) {
	now := time.Now()
	// 撤销行从 revoked_at 起算保留；未撤销行以**绝对到期列**为准（0 = 存量行，
	// 按 created_at + 90 天兜底），再留 sessionKeepAfterDeath 的回看窗。
	// web 会话的**空闲** 7 天超时不参与删行——它只影响验票，按 last_seen_at 删会
	// 把一台刚闲置过久、仍在回看窗内的行提前抹掉。
	keep := now.Add(-sessionKeepAfterDeath).UnixMilli()
	if _, err := pool.ExecContext(db.SlowCtx(),
		`DELETE FROM sessions
		 WHERE (revoked_at IS NOT NULL AND revoked_at < ?)
		    OR (revoked_at IS NULL AND (
		         (absolute_expires_at > 0 AND absolute_expires_at < ?)
		         OR created_at < ?))`,
		keep, keep, now.Add(-tokenTTL-sessionKeepAfterDeath).UnixMilli()); err != nil {
		slog.Warn("清理过期会话行失败（下次发码再试）", "err", err)
	}
}
