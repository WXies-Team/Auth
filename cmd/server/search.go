package main

import (
	"errors"
	"log/slog"
	"net/http"
	"strings"

	"github.com/WXies-Team/Auth/internal/auth"
	"github.com/WXies-Team/Auth/internal/search"
)

type searchRequest struct {
	App        string   `json:"app"`
	UID        int64    `json:"uid"`
	Objective  string   `json:"objective"`
	Queries    []string `json:"queries"`
	MaxResults int      `json:"maxResults"`
}

func searchHandler(svc *search.Service) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var req searchRequest
		if !decodeOr400(w, r, &req) {
			return
		}
		if !auth.AppAllowed(req.App) || req.UID < 1000000 || req.UID > 9999999 {
			writeError(w, http.StatusBadRequest, "参数不正确，请检查 app 与 uid 字段后重试")
			return
		}
		if strings.TrimSpace(req.Objective) == "" || len(req.Queries) == 0 {
			writeError(w, http.StatusBadRequest, "objective 与 queries 不能为空")
			return
		}
		resp, err := svc.Search(r.Context(), req.UID, req.Objective, req.Queries, req.MaxResults)
		switch {
		case errors.Is(err, search.ErrRateLimit):
			w.Header().Set("Retry-After", "60")
			writeError(w, http.StatusTooManyRequests, "搜索过于频繁，请稍后再试")
		case errors.Is(err, search.ErrDisabled):
			writeError(w, http.StatusServiceUnavailable, "联网搜索暂未开启")
		case errors.Is(err, search.ErrUpstream):
			writeError(w, http.StatusServiceUnavailable, "联网搜索暂不可用，请稍后重试")
		case err != nil:
			// 内部错误（DB/序列化）不进回执；caller 拿到固定文案，根因进日志。
			slog.Error("联网搜索失败", "err", err)
			writeError(w, http.StatusInternalServerError, "联网搜索暂不可用，请稍后重试")
		default:
			writeResult(w, resp, nil)
		}
	})
}
