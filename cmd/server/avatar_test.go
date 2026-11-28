package main

import (
	"net/http"
	"strings"
	"testing"
	"time"
)

// /avatar/{uid} 的暴露面：只放行环回来源（与 /internal/* 同款），公网 403；
// 环回下存在的账号回占位 SVG、未知 uid 回 404。下游站点（短链）靠这条取头像，
// 浏览器不能直连——否则头像能按自增 uid 枚举。
func TestAvatarRoute(t *testing.T) {
	e := newRouteEnv(t)

	if rec := e.do(t, "GET", "/internal/avatar/1", "", nil); rec.Code != http.StatusForbidden {
		t.Errorf("公网来源应 403，得到 %d", rec.Code)
	}

	uid := int64(7655001)
	if _, err := e.pool.Exec(
		"INSERT INTO users (id, email, password_hash, created_at) VALUES (?,?,?,?)",
		uid, "avatar-route@example.com", "x", time.Now().UnixMilli()); err != nil {
		t.Fatalf("落账号: %v", err)
	}
	if _, err := e.pool.Exec(
		"INSERT INTO user_profile (user_id, nickname, avatar_color, updated_at) VALUES (?,?,?,?)",
		uid, "阿橘", 4, time.Now().UnixMilli()); err != nil {
		t.Fatalf("落档案: %v", err)
	}

	loop := func(r *http.Request) { r.RemoteAddr = "127.0.0.1:51234" }
	rec := e.do(t, "GET", "/internal/avatar/7655001", "", loop)
	if rec.Code != http.StatusOK {
		t.Fatalf("环回来源应 200，得到 %d（%s）", rec.Code, rec.Body.String())
	}
	if ct := rec.Header().Get("Content-Type"); !strings.HasPrefix(ct, "image/svg+xml") {
		t.Errorf("无上传图应回 SVG 占位，Content-Type 得到 %q", ct)
	}
	if !strings.Contains(rec.Body.String(), ">阿</text>") {
		t.Errorf("占位图应带昵称首字，得到 %s", rec.Body.String())
	}

	if rec := e.do(t, "GET", "/internal/avatar/999999999", "", loop); rec.Code != http.StatusNotFound {
		t.Errorf("未知 uid 应 404，得到 %d", rec.Code)
	}
	if rec := e.do(t, "GET", "/internal/avatar/not-a-number", "", loop); rec.Code != http.StatusNotFound {
		t.Errorf("非数字 uid 应 404，得到 %d", rec.Code)
	}
}
