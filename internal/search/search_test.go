package search

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

// fakeMCP 模拟 Parallel free 的最小 MCP 端点：initialize 下发 session，
// tools/call 用 SSE data: 返回 web_search 结果。
func fakeMCP(t *testing.T, searchStatus int) *httptest.Server {
	t.Helper()
	return httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/mcp" {
			http.NotFound(w, r)
			return
		}
		var body struct {
			ID     int    `json:"id"`
			Method string `json:"method"`
		}
		_ = json.NewDecoder(r.Body).Decode(&body)
		switch body.Method {
		case "initialize":
			w.Header().Set("Mcp-Session-Id", "sid-test")
			w.Header().Set("Content-Type", "text/event-stream")
			fmt.Fprintf(w, "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":%d,\"result\":{}}\n\n", body.ID)
		case "notifications/initialized":
			w.WriteHeader(http.StatusAccepted)
		case "tools/call":
			if r.Header.Get("Mcp-Session-Id") != "sid-test" {
				http.Error(w, "missing session", http.StatusBadRequest)
				return
			}
			if searchStatus != 0 {
				http.Error(w, "limited", searchStatus)
				return
			}
			content := `{"results":[{"title":"卫龙魔芋爽","url":"https://example.com/a","excerpts":["每100克 123 千卡"]},{"title":"第二","url":"https://example.com/b","excerpts":["x"]}]}`
			payload, _ := json.Marshal(map[string]any{
				"jsonrpc": "2.0", "id": body.ID,
				"result": map[string]any{
					"content": []map[string]string{{"type": "text", "text": content}},
				},
			})
			w.Header().Set("Content-Type", "text/event-stream")
			fmt.Fprintf(w, "event: message\ndata: %s\n\n", payload)
		default:
			http.Error(w, "unknown method", http.StatusBadRequest)
		}
	}))
}

func testService(url string) *Service {
	cfg := map[string]string{
		"search_enabled":         "true",
		"search_provider":        "parallel_free",
		"search_mcp_url":         url,
		"search_timeout_ms":      "3000",
		"search_max_results":     "3",
		"search_rate_per_minute": "100",
		"search_concurrency":     "10",
		"search_daily_per_user":  "100",
		"search_daily_global":    "1000",
	}
	return New(nil, func(key, def string) string {
		if v, ok := cfg[key]; ok {
			return v
		}
		return def
	})
}

func TestSearchMCPParsesSSE(t *testing.T) {
	srv := fakeMCP(t, 0)
	defer srv.Close()
	resp, err := testService(srv.URL+"/mcp").Search(context.Background(), 1234567, "查营养成分", []string{"卫龙 魔芋爽 营养成分表"}, 3)
	if err != nil {
		t.Fatalf("搜索失败: %v", err)
	}
	if len(resp.Results) != 2 || resp.Results[0].Title != "卫龙魔芋爽" {
		t.Fatalf("结果解析错: %+v", resp)
	}
	if resp.Results[0].Excerpt != "每100克 123 千卡" {
		t.Errorf("摘录错: %q", resp.Results[0].Excerpt)
	}
}

func TestSearch429IsRateLimit(t *testing.T) {
	srv := fakeMCP(t, http.StatusTooManyRequests)
	defer srv.Close()
	_, err := testService(srv.URL+"/mcp").Search(context.Background(), 1234567, "查", []string{"q"}, 3)
	if !errors.Is(err, ErrRateLimit) {
		t.Fatalf("429 应映射为 ErrRateLimit，实得 %v", err)
	}
}

func TestSearchDisabled(t *testing.T) {
	svc := New(nil, func(key, def string) string {
		if key == "search_enabled" {
			return "false"
		}
		return def
	})
	if _, err := svc.Search(context.Background(), 1, "x", []string{"q"}, 3); !errors.Is(err, ErrDisabled) {
		t.Fatalf("应返回 ErrDisabled，实得 %v", err)
	}
}

func TestReadSSEHandlesLargeFrame(t *testing.T) {
	large := strings.Repeat("x", 100<<10)
	raw, err := readSSE(strings.NewReader("data: {\"ok\":true,\"text\":\"" + large + "\"}\n\n"))
	if err != nil {
		t.Fatalf("大帧不应报 token too long: %v", err)
	}
	if !strings.Contains(string(raw), large[:100]) {
		t.Fatal("大帧内容丢失")
	}
}

func TestReadSSEIgnoresHeartbeat(t *testing.T) {
	raw, err := readSSE(strings.NewReader(": ping\nevent: message\ndata: {\"ok\":true}\n\n"))
	if err != nil {
		t.Fatal(err)
	}
	if string(raw) != `{"ok":true}` {
		t.Fatalf("SSE 解析错: %q", raw)
	}
}

func TestCleanQueriesCapsAndDedupes(t *testing.T) {
	got := cleanQueries([]string{" a ", "a", "", "b", "c", "d"})
	if len(got) != 3 || got[0] != "a" || got[2] != "c" {
		t.Fatalf("queries 归一错: %+v", got)
	}
}
