// Package search 是 Parallel free MCP 的集中搜索网关。
//
// 免费层是匿名 MCP（web_search），限速不公开，所以这里只做四件事：
// 1) 一次进程内 MCP session 复用；2) 按 query 缓存；3) 按 uid 限流/日额；
// 4) 把结果压成 top N 短摘录。营养判断不在这里，调用方只拿到搜索结果。
package search

import (
	"bufio"
	"bytes"
	"context"
	"crypto/sha256"
	"database/sql"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"strconv"
	"strings"
	"sync"
	"time"
)

const (
	defaultMCPURL   = "https://mcp.parallel.ai/mcp"
	defaultTimeout  = 3 * time.Second
	defaultMaxItems = 3
	maxResponseSize = 256 << 10
	maxExcerptRunes = 1200
	// maxObjectiveRunes 是检索意图的长度上限：上游按语义检索，500 字已远超
	// 任何真实餐名/品牌描述；再长只会把缓存行撑大。
	maxObjectiveRunes = 500
)

var (
	ErrDisabled  = errors.New("search disabled")
	ErrRateLimit = errors.New("search rate limited")
	ErrUpstream  = errors.New("search upstream failed")
)

// Result 是对调用方暴露的一条搜索结果。
type Result struct {
	Title   string `json:"title"`
	URL     string `json:"url"`
	Excerpt string `json:"excerpt"`
}

// Response 是 /internal/search 的业务回执。
type Response struct {
	OK       bool     `json:"ok"`
	Cached   bool     `json:"cached"`
	Provider string   `json:"provider"`
	Results  []Result `json:"results"`
}

type Config func(key, def string) string

type Service struct {
	pool *sql.DB
	cfg  Config
	hc   *http.Client

	mu       sync.Mutex
	session  string
	inflight map[string]*call
	rate     map[int64][]time.Time
	slots    map[int64][]time.Time
}

type call struct {
	done chan struct{}
	resp Response
	err  error
}

func New(pool *sql.DB, cfg Config) *Service {
	return &Service{
		pool: pool, cfg: cfg,
		hc:       &http.Client{Timeout: 6 * time.Second},
		inflight: map[string]*call{},
		rate:     map[int64][]time.Time{},
		slots:    map[int64][]time.Time{},
	}
}

// enabled 读总开关。配置中心把布尔统一存成 "1"/"0"，手工写库也可能是
// true/false/on/off，所以按「显式关闭值」判定，其余（含未配置）视为开启。
func (s *Service) enabled() bool {
	switch strings.ToLower(strings.TrimSpace(s.cfg("search_enabled", "true"))) {
	case "0", "false", "off", "no":
		return false
	}
	return true
}

func (s *Service) intCfg(key string, def int) int {
	v := strings.TrimSpace(s.cfg(key, ""))
	if v == "" {
		return def
	}
	n, err := strconv.Atoi(v)
	if err != nil {
		return def
	}
	return n
}

// Search 是唯一入口：缓存 → 限流/并发/日额 → MCP → 回写缓存。
func (s *Service) Search(ctx context.Context, uid int64, objective string, queries []string, maxResults int) (Response, error) {
	if !s.enabled() {
		return Response{}, ErrDisabled
	}
	if s.cfg("search_provider", "parallel_free") != "parallel_free" {
		return Response{}, ErrDisabled
	}
	objective = strings.TrimSpace(objective)
	// 上游只用来生成检索意图，超长输入不会更准，只会把 MEDIUMTEXT 缓存撑大。
	if r := []rune(objective); len(r) > maxObjectiveRunes {
		objective = string(r[:maxObjectiveRunes])
	}
	queries = cleanQueries(queries)
	if objective == "" || len(queries) == 0 {
		return Response{}, fmt.Errorf("objective/queries 不能为空")
	}
	cfgMax := s.intCfg("search_max_results", defaultMaxItems)
	if cfgMax <= 0 || cfgMax > 5 {
		cfgMax = defaultMaxItems
	}
	if maxResults <= 0 || maxResults > cfgMax {
		maxResults = cfgMax
	}
	key := cacheKey(objective, queries, maxResults)
	// 限流放在缓存之前：缓存命中也要点库（SELECT + hit_count UPDATE），
	// 同 query 洪峰若绕过限流，等于把缓存变成 DB 放大器。
	if !s.allowRate(uid) {
		return Response{}, ErrRateLimit
	}
	if resp, ok := s.cacheGet(ctx, key); ok {
		resp.Cached = true
		return resp, nil
	}
	// single-flight 按 (uid, query) 聚合：跨用户共享会把 A 的 429/成功结果
	// 直接发给 B，也会绕过 B 自己的日额。
	flightKey := strconv.FormatInt(uid, 10) + "|" + key
	s.mu.Lock()
	if c := s.inflight[flightKey]; c != nil {
		s.mu.Unlock()
		select {
		case <-c.done:
			return c.resp, c.err
		case <-ctx.Done():
			return Response{}, ctx.Err()
		}
	}
	c := &call{done: make(chan struct{})}
	s.inflight[flightKey] = c
	s.mu.Unlock()
	defer func() {
		s.mu.Lock()
		delete(s.inflight, flightKey)
		s.mu.Unlock()
		close(c.done)
	}()

	if !s.acquire(uid) {
		c.err = ErrRateLimit
		return c.resp, c.err
	}
	defer s.release(uid)
	if !s.allowDaily(ctx, uid) {
		c.err = ErrRateLimit
		return c.resp, c.err
	}

	timeout := time.Duration(s.intCfg("search_timeout_ms", int(defaultTimeout/time.Millisecond))) * time.Millisecond
	if timeout <= 0 || timeout > 10*time.Second {
		timeout = defaultTimeout
	}
	callCtx, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()
	results, err := s.mcpSearch(callCtx, objective, queries, maxResults)
	if err != nil {
		slog.Warn("Parallel 搜索失败", "err", err, "objective_hash", shortHash(objective))
		c.err = ErrUpstream
		if errors.Is(err, ErrRateLimit) {
			c.err = ErrRateLimit
		}
		return c.resp, c.err
	}
	c.resp = Response{OK: true, Provider: "parallel_free", Results: results}
	// 缓存回写与用量入账不跟随请求取消（客户端断开也要记账），但必须有独立
	// deadline：WithoutCancel 单独用会让 DB 挂起时 goroutine 无限期占着连接。
	writeCtx, cancel := context.WithTimeout(context.WithoutCancel(ctx), 5*time.Second)
	s.cachePut(writeCtx, key, objective, c.resp)
	s.consume(writeCtx, uid)
	cancel()
	return c.resp, nil
}

func cleanQueries(in []string) []string {
	out := make([]string, 0, len(in))
	seen := map[string]bool{}
	for _, q := range in {
		q = strings.TrimSpace(q)
		if q == "" || len([]rune(q)) > 80 || seen[q] {
			continue
		}
		seen[q] = true
		out = append(out, q)
		if len(out) == 3 {
			break
		}
	}
	return out
}

func cacheKey(objective string, queries []string, max int) string {
	h := sha256.New()
	io.WriteString(h, "parallel_free\x00")
	io.WriteString(h, objective)
	for _, q := range queries {
		io.WriteString(h, "\x00"+q)
	}
	io.WriteString(h, "\x00"+strconv.Itoa(max))
	return hex.EncodeToString(h.Sum(nil))
}

func shortHash(s string) string {
	h := sha256.Sum256([]byte(s))
	return hex.EncodeToString(h[:6])
}

// ---- 额度（进程内速率/并发 + DB 日额） ----

func (s *Service) allowRate(uid int64) bool {
	now := time.Now()
	limit := s.intCfg("search_rate_per_minute", 10)
	s.mu.Lock()
	defer s.mu.Unlock()
	// 键按 uid 增长：超过阈值时清掉整窗无命中的键，避免长期运行无界增长。
	if len(s.rate) > 4096 {
		for k, hits := range s.rate {
			if len(hits) == 0 || now.Sub(hits[len(hits)-1]) > time.Minute {
				delete(s.rate, k)
			}
		}
	}
	live := s.rate[uid]
	out := live[:0]
	for _, t := range live {
		if now.Sub(t) < time.Minute {
			out = append(out, t)
		}
	}
	if len(out) >= limit {
		s.rate[uid] = out
		return false
	}
	s.rate[uid] = append(out, now)
	return true
}

func (s *Service) acquire(uid int64) bool {
	now := time.Now()
	limit := s.intCfg("search_concurrency", 4)
	s.mu.Lock()
	defer s.mu.Unlock()
	if len(s.slots) > 4096 {
		for k, hits := range s.slots {
			if len(hits) == 0 || now.Sub(hits[len(hits)-1]) > 10*time.Minute {
				delete(s.slots, k)
			}
		}
	}
	live := s.slots[uid]
	out := live[:0]
	for _, t := range live {
		if now.Sub(t) < 10*time.Minute {
			out = append(out, t)
		}
	}
	if len(out) >= limit {
		s.slots[uid] = out
		return false
	}
	s.slots[uid] = append(out, now)
	return true
}

func (s *Service) release(uid int64) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if n := len(s.slots[uid]); n > 0 {
		s.slots[uid] = s.slots[uid][:n-1]
	}
}

func (s *Service) allowDaily(ctx context.Context, uid int64) bool {
	if s.pool == nil {
		return true
	}
	day := time.Now().Format("2006-01-02")
	userLimit := s.intCfg("search_daily_per_user", 50)
	globalLimit := s.intCfg("search_daily_global", 500)
	var n int
	if err := s.pool.QueryRowContext(ctx, "SELECT `count` FROM search_usage WHERE scope='user' AND subject=? AND day=?", strconv.FormatInt(uid, 10), day).Scan(&n); err != nil && !errors.Is(err, sql.ErrNoRows) {
		return true // fail-open：额度库抖动不该把搜索整体打停
	}
	if n >= userLimit {
		return false
	}
	n = 0
	if err := s.pool.QueryRowContext(ctx, "SELECT `count` FROM search_usage WHERE scope='global' AND subject='' AND day=?", day).Scan(&n); err != nil && !errors.Is(err, sql.ErrNoRows) {
		return true
	}
	return n < globalLimit
}

func (s *Service) consume(ctx context.Context, uid int64) {
	if s.pool == nil {
		return
	}
	day := time.Now().Format("2006-01-02")
	for _, row := range []struct{ scope, subject string }{
		{"user", strconv.FormatInt(uid, 10)},
		{"global", ""},
	} {
		_, err := s.pool.ExecContext(ctx, "INSERT INTO search_usage (scope,subject,day,`count`) VALUES (?,?,?,1) ON DUPLICATE KEY UPDATE `count`=`count`+1", row.scope, row.subject, day)
		if err != nil {
			slog.Warn("搜索用量入账失败", "scope", row.scope, "err", err)
		}
	}
}

func (s *Service) cacheGet(ctx context.Context, key string) (Response, bool) {
	if s.pool == nil {
		return Response{}, false
	}
	var raw string
	err := s.pool.QueryRowContext(ctx, "SELECT response_json FROM search_cache WHERE query_hash=? AND expires_at>?", key, time.Now().UnixMilli()).Scan(&raw)
	if err != nil {
		return Response{}, false
	}
	var resp Response
	if json.Unmarshal([]byte(raw), &resp) != nil {
		return Response{}, false
	}
	_, _ = s.pool.ExecContext(ctx, "UPDATE search_cache SET hit_count=hit_count+1 WHERE query_hash=?", key)
	return resp, true
}

func (s *Service) cachePut(ctx context.Context, key, norm string, resp Response) {
	if s.pool == nil {
		return
	}
	b, err := json.Marshal(resp)
	if err != nil {
		return
	}
	ttl := time.Duration(s.intCfg("search_cache_ttl_hours", 168)) * time.Hour
	now := time.Now()
	_, err = s.pool.ExecContext(ctx, `INSERT INTO search_cache
		(query_hash,query_norm,provider,response_json,created_at,expires_at,hit_count)
		VALUES (?,?,?,?,?,?,0)
		ON DUPLICATE KEY UPDATE response_json=VALUES(response_json), expires_at=VALUES(expires_at), provider=VALUES(provider)`,
		key, norm, "parallel_free", string(b), now.UnixMilli(), now.Add(ttl).UnixMilli())
	if err != nil {
		slog.Warn("搜索缓存写入失败", "err", err)
	}
}

// ---- MCP ----

type mcpSearchResponse struct {
	Results []struct {
		Title    string   `json:"title"`
		URL      string   `json:"url"`
		Excerpts []string `json:"excerpts"`
	} `json:"results"`
}

func (s *Service) mcpSearch(ctx context.Context, objective string, queries []string, max int) ([]Result, error) {
	sid, err := s.ensureSession(ctx)
	if err != nil {
		return nil, err
	}
	args := map[string]any{
		"objective":      objective,
		"search_queries": queries,
	}
	body := map[string]any{
		"jsonrpc": "2.0", "id": 2, "method": "tools/call",
		"params": map[string]any{"name": "web_search", "arguments": args},
	}
	raw, err := s.postMCP(ctx, sid, body)
	if err != nil {
		s.resetSession()
		return nil, err
	}
	var rpc struct {
		Result struct {
			Content []struct {
				Type string `json:"type"`
				Text string `json:"text"`
			} `json:"content"`
		} `json:"result"`
		Error any `json:"error"`
	}
	if err := json.Unmarshal(raw, &rpc); err != nil {
		return nil, fmt.Errorf("解析 mcp 响应: %w", err)
	}
	if rpc.Error != nil {
		return nil, fmt.Errorf("mcp tools/call 失败: %v", rpc.Error)
	}
	if len(rpc.Result.Content) == 0 || rpc.Result.Content[0].Text == "" {
		return nil, fmt.Errorf("mcp 空 content")
	}
	var sr mcpSearchResponse
	if err := json.Unmarshal([]byte(rpc.Result.Content[0].Text), &sr); err != nil {
		return nil, fmt.Errorf("解析 web_search 结果: %w", err)
	}
	out := make([]Result, 0, max)
	for _, r := range sr.Results {
		if len(out) >= max {
			break
		}
		ex := ""
		if len(r.Excerpts) > 0 {
			ex = r.Excerpts[0]
		}
		out = append(out, Result{Title: strings.TrimSpace(r.Title), URL: strings.TrimSpace(r.URL), Excerpt: truncateRunes(ex, maxExcerptRunes)})
	}
	return out, nil
}

func (s *Service) ensureSession(ctx context.Context) (string, error) {
	s.mu.Lock()
	if s.session != "" {
		sid := s.session
		s.mu.Unlock()
		return sid, nil
	}
	s.mu.Unlock()
	body := map[string]any{
		"jsonrpc": "2.0", "id": 1, "method": "initialize",
		"params": map[string]any{
			"protocolVersion": "2025-06-18",
			"capabilities":    map[string]any{},
			"clientInfo":      map[string]any{"name": "horatio-auth-search", "version": "1.0"},
		},
	}
	raw, sid, err := s.postMCPWithSession(ctx, "", body)
	if err != nil {
		return "", err
	}
	_ = raw
	if sid == "" {
		return "", fmt.Errorf("mcp 未返回 session")
	}
	s.mu.Lock()
	s.session = sid
	s.mu.Unlock()
	// notifications/initialized 不关心回执；失败不阻断首次调用。
	_, _ = s.postMCP(ctx, sid, map[string]any{"jsonrpc": "2.0", "method": "notifications/initialized"})
	return sid, nil
}

func (s *Service) resetSession() {
	s.mu.Lock()
	s.session = ""
	s.mu.Unlock()
}

func (s *Service) postMCP(ctx context.Context, sid string, body any) ([]byte, error) {
	raw, _, err := s.postMCPWithSession(ctx, sid, body)
	return raw, err
}

func (s *Service) postMCPWithSession(ctx context.Context, sid string, body any) ([]byte, string, error) {
	b, err := json.Marshal(body)
	if err != nil {
		return nil, "", err
	}
	url := s.cfg("search_mcp_url", defaultMCPURL)
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, url, bytes.NewReader(b))
	if err != nil {
		return nil, "", err
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Accept", "application/json, text/event-stream")
	if sid != "" {
		req.Header.Set("Mcp-Session-Id", sid)
	}
	resp, err := s.hc.Do(req)
	if err != nil {
		return nil, "", err
	}
	defer resp.Body.Close()
	newSID := resp.Header.Get("Mcp-Session-Id")
	if resp.StatusCode == http.StatusTooManyRequests {
		return nil, newSID, ErrRateLimit
	}
	if resp.StatusCode < 200 || resp.StatusCode > 299 {
		io.Copy(io.Discard, io.LimitReader(resp.Body, 4096))
		return nil, newSID, fmt.Errorf("mcp http %d", resp.StatusCode)
	}
	data, err := readSSE(resp.Body)
	if err != nil {
		return nil, newSID, err
	}
	return data, newSID, nil
}

func readSSE(r io.Reader) ([]byte, error) {
	sc := bufio.NewScanner(io.LimitReader(r, maxResponseSize))
	// Parallel 单条响应实测 ~75KB，默认 64KB token 上限会直接报 token too long。
	sc.Buffer(make([]byte, 64<<10), maxResponseSize)
	var block []string
	var fallback []byte
	for sc.Scan() {
		line := sc.Text()
		if strings.HasPrefix(line, "data:") {
			block = append(block, strings.TrimSpace(strings.TrimPrefix(line, "data:")))
			continue
		}
		if line != "" || len(block) == 0 {
			continue
		}
		joined := []byte(strings.Join(block, "\n"))
		block = block[:0]
		if isJSONRPCResponse(joined) {
			return joined, nil
		}
		fallback = joined
	}
	if err := sc.Err(); err != nil {
		return nil, err
	}
	if len(block) > 0 {
		joined := []byte(strings.Join(block, "\n"))
		if isJSONRPCResponse(joined) {
			return joined, nil
		}
		fallback = joined
	}
	if len(fallback) > 0 {
		return fallback, nil
	}
	return nil, fmt.Errorf("mcp 空响应")
}

// isJSONRPCResponse 跳过 progress/notification 帧：真正的响应带 id 或 result/error。
func isJSONRPCResponse(data []byte) bool {
	var m map[string]json.RawMessage
	if json.Unmarshal(data, &m) != nil {
		return false
	}
	_, hasID := m["id"]
	_, hasResult := m["result"]
	_, hasError := m["error"]
	return hasID || hasResult || hasError
}

func truncateRunes(s string, n int) string {
	s = strings.TrimSpace(s)
	r := []rune(s)
	if len(r) <= n {
		return s
	}
	return string(r[:n])
}
