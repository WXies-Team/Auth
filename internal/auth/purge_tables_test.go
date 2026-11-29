package auth

import (
	"os"
	"regexp"
	"strings"
	"testing"
)

// 注销清库的结构性守卫：schema.sql 里任何带 uid / user_id 列的 PII 表都必须
// 出现在 purgeAccount 的清单里，或明确列进下面的豁免表。新增表忘了清理时，
// 这个测试直接红，不依赖 TEST_MYSQL_DSN。
func TestPurgeCoversEveryUserScopedTable(t *testing.T) {
	raw, err := os.ReadFile("../db/schema.sql")
	if err != nil {
		t.Fatalf("读 schema.sql: %v", err)
	}
	tableRe := regexp.MustCompile(`(?s)CREATE TABLE IF NOT EXISTS (\w+) \((.*?)\) ENGINE`)
	colRe := regexp.MustCompile(`(?m)^\s*(uid|user_id)\s`)

	handled := make(map[string]bool)
	for _, tb := range purgeByUserID {
		handled[tb] = true
	}
	for _, tb := range purgeByUID {
		handled[tb] = true
	}
	// 豁免：按其它键清（email / subject / id）、或只做匿名化。
	exempt := map[string]bool{
		"sessions":     true, // 单独按 user_id 删除
		"otp_codes":    true, // 按 email 删除
		"users":        true, // 最后按 id 删除
		"audit_logs":   true, // 只匿名化 actor_email，保留事件
		"ai_usage":     true, // subject 列存 uid 十进制串
		"search_usage": true, // subject 列存 uid 十进制串
	}

	found := 0
	for _, m := range tableRe.FindAllStringSubmatch(string(raw), -1) {
		table, body := m[1], m[2]
		if !colRe.MatchString(body) {
			continue
		}
		found++
		if !handled[table] && !exempt[table] {
			t.Errorf("表 %s 带 uid/user_id 列，但不在注销清理清单里", table)
		}
	}
	if found == 0 {
		t.Fatal("没有解析到任何带 uid/user_id 的表，schema 解析规则可能已失效")
	}
}

// 清单本身要能被 SQL 直接拼接：只允许小写字母与下划线，杜绝把外部输入带进表名。
func TestPurgeTableNamesAreIdentifiers(t *testing.T) {
	idRe := regexp.MustCompile(`^[a-z][a-z0-9_]*$`)
	for _, tb := range append(append([]string{}, purgeByUserID...), purgeByUID...) {
		if !idRe.MatchString(tb) {
			t.Errorf("表名 %q 不是合法标识符", tb)
		}
		if strings.ContainsAny(tb, " ;`'\"") {
			t.Errorf("表名 %q 含可疑字符", tb)
		}
	}
}
