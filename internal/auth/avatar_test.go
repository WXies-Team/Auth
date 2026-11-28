package auth

import (
	"bytes"
	"encoding/base64"
	"strings"
	"testing"
)

// 有上传头像：原样回解码后的字节与对应的 Content-Type，updated_at 透传（ETag 用）。
func TestAvatarReturnsUploadedImage(t *testing.T) {
	svc, mailer := newTestService(t)
	reg := registerViaCode(t, svc, mailer, "avatar-img@example.com", "secret123")
	caller, err := svc.ValidUserID("Bearer " + reg.Token)
	if err != nil {
		t.Fatalf("校验失败: %v", err)
	}

	// PNG 魔数的 base64 前缀（iVBOR）决定 Content-Type；内容是假字节，够用。
	raw := []byte("\x89PNG\r\n\x1a\n" + strings.Repeat("x", 64))
	b64 := base64.StdEncoding.EncodeToString(raw)
	if _, err := svc.UpdateProfile(caller, putReq("阿橘", 2, &b64)); err != nil {
		t.Fatalf("写档案: %v", err)
	}

	data, ctype, updatedAt, found, err := svc.Avatar(caller.UID)
	if err != nil {
		t.Fatalf("读头像: %v", err)
	}
	if !found {
		t.Fatal("账号存在，found 应为 true")
	}
	if ctype != "image/png" {
		t.Errorf("Content-Type 应为 image/png，得到 %q", ctype)
	}
	if !bytes.Equal(data, raw) {
		t.Errorf("应原样回解码后的上传字节，长度 %d vs %d", len(data), len(raw))
	}
	if updatedAt <= 0 {
		t.Errorf("updatedAt 应推进，得到 %d", updatedAt)
	}
}

// 没有上传头像：回「首字 + 主题色」SVG，Content-Type 为 svg，颜色取档案里的色板下标。
func TestAvatarFallsBackToInitialsSVG(t *testing.T) {
	svc, mailer := newTestService(t)
	reg := registerViaCode(t, svc, mailer, "avatar-color@example.com", "secret123")
	caller, err := svc.ValidUserID("Bearer " + reg.Token)
	if err != nil {
		t.Fatalf("校验失败: %v", err)
	}
	// avatarColor 3 = palette[3]；avatar 传 nil 表示无图。
	if _, err := svc.UpdateProfile(caller, putReq("阿橘", 3, nil)); err != nil {
		t.Fatalf("写档案: %v", err)
	}

	data, ctype, _, found, err := svc.Avatar(caller.UID)
	if err != nil || !found {
		t.Fatalf("读头像: found=%v err=%v", found, err)
	}
	if !strings.HasPrefix(ctype, "image/svg+xml") {
		t.Errorf("Content-Type 应为 svg，得到 %q", ctype)
	}
	svg := string(data)
	if !strings.Contains(svg, ">"+"阿"+"</text>") {
		t.Errorf("SVG 应包含昵称首字，得到 %s", svg)
	}
	if !strings.Contains(svg, avatarPalette[3]) {
		t.Errorf("SVG 底色应为色板第 3 项 %s，得到 %s", avatarPalette[3], svg)
	}
}

// 没写过档案（无 user_profile 行）：昵称取邮箱 @ 前一段；越界色号回落色板首位；
// 首字大写、XML 特殊字符被转义。
func TestAvatarDefaultsAndEscaping(t *testing.T) {
	svc, mailer := newTestService(t)
	reg := registerViaCode(t, svc, mailer, "avatar-default@example.com", "secret123")
	caller, err := svc.ValidUserID("Bearer " + reg.Token)
	if err != nil {
		t.Fatalf("校验失败: %v", err)
	}

	data, _, _, found, err := svc.Avatar(caller.UID)
	if err != nil || !found {
		t.Fatalf("读头像: found=%v err=%v", found, err)
	}
	svg := string(data)
	if !strings.Contains(svg, ">A</text>") {
		t.Errorf("无档案时首字应取邮箱首字母并大写，得到 %s", svg)
	}
	if !strings.Contains(svg, avatarPalette[0]) {
		t.Errorf("无档案时底色应取色板首位 %s，得到 %s", avatarPalette[0], svg)
	}

	// 越界色号 + 需要转义的首字
	if _, err := svc.UpdateProfile(caller, putReq("<橘", 99, nil)); err != nil {
		t.Fatalf("写档案: %v", err)
	}
	data, _, _, _, err = svc.Avatar(caller.UID)
	if err != nil {
		t.Fatalf("读头像: %v", err)
	}
	svg = string(data)
	if strings.Contains(svg, "<橘") {
		t.Errorf("昵称里的 < 必须转义，得到 %s", svg)
	}
	if !strings.Contains(svg, ">&lt;</text>") {
		t.Errorf("应包含转义后的首字，得到 %s", svg)
	}
	if !strings.Contains(svg, avatarPalette[0]) {
		t.Errorf("越界色号应回落到色板首位，得到 %s", svg)
	}
}

// 不存在的 uid：found=false（路由层据此回 404），且不返回数据。
func TestAvatarUnknownUID(t *testing.T) {
	svc, _ := newTestService(t)

	data, _, _, found, err := svc.Avatar(999999999)
	if err != nil {
		t.Fatalf("读头像: %v", err)
	}
	if found || data != nil {
		t.Errorf("未知 uid 应 found=false 且无数据，得到 found=%v data=%q", found, data)
	}
}

// 纯函数部分不依赖测试库：占位 SVG 的首字/大写/转义、色板回落、类型判定。
func TestAvatarSVGAndContentType(t *testing.T) {
	svg := string(avatarSVG("  miranda ", 5))
	if !strings.Contains(svg, ">M</text>") {
		t.Errorf("首字应大写，得到 %s", svg)
	}
	if !strings.Contains(svg, avatarPalette[5]) {
		t.Errorf("底色应取色板第 5 项，得到 %s", svg)
	}
	if !strings.Contains(svg, `width="96"`) || !strings.Contains(svg, `rx="48"`) {
		t.Errorf("应为 96 见方圆底，得到 %s", svg)
	}

	// 空白昵称 → "?"；越界/负色号 → 色板首位
	for _, color := range []int{-1, 99} {
		svg = string(avatarSVG("   ", color))
		if !strings.Contains(svg, ">?</text>") || !strings.Contains(svg, avatarPalette[0]) {
			t.Errorf("空白昵称/越界色号应回落 ? + 首位色，得到 %s", svg)
		}
	}

	cases := map[string]string{
		"/9j/4AAQ": "image/jpeg",
		"iVBORw0K": "image/png",
		"R0lGODlh": "image/gif",
		"UklGRiQA": "image/webp",
		"AAAA":     "image/jpeg",
	}
	for prefix, want := range cases {
		if got := avatarContentType(prefix); got != want {
			t.Errorf("前缀 %q 应判为 %s，得到 %s", prefix, want, got)
		}
	}
}
