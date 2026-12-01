package auth

import (
	"html"
	"log/slog"
	"strconv"
	"strings"
	"sync/atomic"
	"time"
	"unicode/utf8"
)

// 邮件模板（2026-11 完全重写）：**结构一套、品牌按 app 换**。本服务统一为两个日记
// 签发验证码与安全通知，收件人看到的应是自己在用的那个 App 的名字——主题前缀、
// 警示句、发件人显示名与托管 logo 都取自下面的品牌注册表；缺省或空 app
// 用中性品牌 Auth（统一账号服务不借任何 App 的名头，也是 web 账号台的默认品牌）。
//
// # 架构：语义内容块 → 两种渲染
//
// 模板不再手写两份平行字符串，而是组装 [mailBody]（内容块 + 顺序），由 render
// 产出 multipart/alternative 的两个部件：HTML 与 text/plain。两形态**同源**，纯文本
// 是结构化降级而不是抄写；注入面收敛到唯一渲染点（html.EscapeString），模板散文
// 一律存原始串（邮箱、设备名、邀请人不再逐处手工转义，也就不需要 stripTags 反解）。
// 块只有四种：段落（正文/警示/次文三语气）、验证码卡、明细卡、主按钮。
//
// # 发件人（与 support@horatio.cn 的组合）
//
// 显示名 = 品牌名本身（热量日记 / 开支日记 / Auth），**不加用途后缀**：
//   - 交易类邮件的业界主流就是纯品牌署名（Benchmark 2026、WP Mail SMTP：密码重置
//     等交易信应来自公司名而非个人）；Gmail 2025 年的显示名指南明确要求显示名只用于
//     标识发件人，禁止把主题/用途/表情塞进显示名，且要保持一致（iContact 摘要
//     support.google.com/a/answer/81126）；
//   - 移动端显示名约 20–25 字符截断（Brevo / Bento），品牌名 4–5 字远在安全线内；
//   - 发件地址 support@horatio.cn 是**可回信地址**而非 no-reply（业界反例清单：
//     no-reply 伤送达率与信任，Mailjet/Userpilot）。
//   - From 域 horatio.cn 与阿里 SMTP 账户同域 → SPF/DKIM/DMARC 对齐天然成立
//     （Gmail sender guidelines：DMARC 要求 From 域与 SPF 或 DKIM 域对齐）。
//
// # 主题行（≤50 字符、移动端 ~43 字符截断，Zoho/Shopify/BentoNow 口径）
//
//   - 统一带【品牌】前缀：中文收件箱的分类惯例（【】是行内惯例），且让「按品牌
//     过滤/搜索」一步成立；
//   - 验证码信 = 前缀 + 用途 + 「验证码」，**不把码放进主题**：主题会显示在锁屏与
//     通知预览里，带外凭据不应在未解锁设备上露出（NIST SP 800-63B 的锁屏口径，
//     SMTPGrid OTP 指南同结论）；preheader 也只写用途与时效，不写码；
//   - 安全警报/回执 = 前缀 + 事件的平实陈述（过去时、零感叹号、零 URGENT——
//     急迫词是钓鱼信号，BentoNow 反例清单），与 h1 同一句话，收件箱与正文对得上。
//
// # 正文结构（逐封块序即结构）
//
//   - preheader：与主题互补（补时效/下一步），隐藏 div + 零宽填充；
//   - 验证码信：**码卡第一屏**（标题之后直接给码）→ 一句用法 → 一条兜底兼安全说明
//     （60 秒重发 + 「不是你操作？」）；**零链接零 CTA**（见下）；
//   - 每封信只留**一句**安全说明（「不是你操作？」或「如果是你，无需操作」），
//     写在内容末尾的次文行：不再另设反钓鱼页脚，避免同一件事在一封信里说两遍；
//   - 页脚：只有固定反钓鱼声明，不再有落款与版权行——品牌名已在卡片上方，
//     文末再署一次是重复；交易信也无需退订链接（Gmail/Yahoo 对交易类豁免）。
//
// # CTA 与链接（行为面）
//
//   - 验证码信**零链接**：OTP 信带登录链接等于教用户在安全邮件里点链接
//     （oqumail OTP 指南「Do not include links in an OTP email」；Mailflow 排除项：
//     营销链接、多 CTA）。要「去哪填码」的引导由发起登记的那一端完成；
//   - 纯安全警报（改绑旧邮箱 / 管理员改邮旧邮箱 / 注销完成）**零可点链接**——
//     警报信再挂按钮只给钓鱼信递刀；下一步用文字说清（Artor 口径）；
//   - 真正要点击的动作（设置新密码 / 撤销注销 / 邀请 / 审查设备）才用 bulletproof
//     按钮：底色与指标落在 <td>（部分中文客户端剥 <a> 内联样式），VML [if mso] 兜底，
//     高 40px（窄屏档，≥44pt 触控目标）；正文次要动作用内联下划线文字链（不靠颜色单独
//     表意，Mailchimp 暗色清单）；
//   - 每个 HTML 里的 href 在 text 部件都有对应脚注行（label：URL），纯文本客户端
//     与图片屏蔽场景不丢出路；
//   - **token 不进统计参数**：不加 UTM、不挂重定向跟踪域——安全信开点击跟踪会
//     被网关预点、烧掉一次性链接（unspam 2026），还会破坏「悬停核对 URL」的反钓鱼
//     训练（UW IT）。正文链接就是带 token 的原生 https 落点。
//
// # 排版与样式（对齐 web 授权页，2026-11 重做）
//
//   - 版式照 OAuth 授权页：画布铺底（授权页 auth-bg 的纯色近似 #F1F5FD）→ 品牌行
//     （32px 标 + 18px 名，居中、下留 24）→ 卡片（448px 上限、纯白、1px #E4E4E4
//     描边、14px 圆角、24px 内边距）→ 20px 标题 → 内容块 → 页脚；
//   - 448px 而不是 600px：600 是邮件的安全上限，授权页卡片本身是 28rem，
//     邮件跟着页面走，单列 + 通栏按钮在窄屏天然成立；关键样式全部内联
//     （Gmail/Outlook 对 <style> 支持不一致），<style> 只放一段窄屏媒体查询；
//   - 字阶四档与页面同源：h1 20、正文 14、元信息/页脚 12、验证码 32（<12 不用）；
//     层级靠字重 + 字距 + 行高成套给：h1 600、-0.01em，正文行高 1.65；
//   - 色板直接取页面语义 token：主色 #226EEC（--primary）、次文 #666666
//     （--muted-foreground）、描边 #E4E4E4（--border）、验证码底 #F0F0F0（--muted）、
//     警示 #A64B08 + 5% 底 + 30% 描边（--warning，与授权页 Alert 同构）；
//   - 深色模式策略是**声明 light + 抗反转配色**，不追 prefers-color-scheme；
//     Apple Mail 需要 color-scheme opt-in 才不自行半反转，故两个 meta 都给；
//   - 文字对比度全部 ≥4.5:1（主文 18.9、次文 5.74、警示 4.9、按钮白字压主色 5.2）；
//     logo 带 alt + 显式宽高，布局表一律 role="presentation"。
//
// 文案三段式：发生了什么 → 细节（时间/设备等，有则列）→ 一个行动入口或
// 一句「不是你操作？」。第二人称短句、零感叹号、零营销语、事件用名词化过去时陈述。

// siteBase 是托管资产与控制台链接的域名常量。邮件里的 https 链接全部由它拼出
// ——模板不接用户输入的 URL。
const siteBase = "https://auth.horatio.cn"

// accountURL 是模板里唯一的自助落点：账号台（自助台），未登录会 302 到登录页。
const accountURL = siteBase + "/web/console/account"

// brand 是一个品牌的全部可换串：外壳共用，换品牌就是换这几个字段。
type brand struct {
	name   string // 品牌名：发件人显示名与卡片上方的品牌行（热量日记 / 开支日记 / Auth）
	prefix string // 主题前缀，如 「【热量日记】」
	// account 是改绑通知里的属格串。中文品牌直接相接（热量日记账号）；中性品牌按
	// 作者定案用「账户」且拉丁名前留一个空格（" Auth 账户"）——中英混排的空格只在这里
	// 与 join 出现，模板不再逐处手写。
	account string
	// primaryHex 是品牌主色在邮件里**承载文字的形态**（CTA 按钮白字底、正文文字
	// 链接）：#3482FF 压白字 3.63:1、压卡 3.51:1 都不到 AA，取同色相压深的
	// #1363D6（白字 5.55 / 压卡 5.36 / 压画布 5.03）。品牌面的 #3482FF 只留在
	// 图标本体里——两者不同值是有意的。图标自身不带投影，边界由容器（网页 CSS /
	// 邮件里的浅色底块）给。
	primaryHex string
	// logoPath 是托管 logo 的站内路径（internal/ui 静态路由）。文件由
	// scripts/mail-logos.mjs 从各产品**正在用的图标**复制/栅格化：账号台 favicon、
	// DiarySite 的卡片图标、短链 favicon、奇奇岛 favicon。genicons 不生成它们。
	logoPath string
	// iconPath 是应用图标的矢量副本（/brand/<slug>-icon.svg：108 视口、Apple 本体 +
	// 字形），由 scripts/mail-logos.mjs 直接复制各产品正在用的 icon.svg，OAuth 同意页
	// 用它显示应用身份（网页位不烘阴影，投影由页面 CSS 加）。
	iconPath string
}

// logoURL 返回邮件里 <img src> 的绝对地址（托管图，非 cid）。
func (b brand) logoURL() string { return siteBase + b.logoPath }

// brands 品牌注册表：键与 JWT aud 白名单（allowedApps）同集，两处一起加。
var brands = map[string]brand{
	"CalorieDiary": {
		name:   "热量日记",
		prefix: "【热量日记】", account: "热量日记账号",
		primaryHex: "#1363D6", logoPath: "/brand/CalorieDiary-mail-128.png",
		iconPath: "/brand/CalorieDiary-icon.svg",
	},
	"ExpenseDiary": {
		name:   "开支日记",
		prefix: "【开支日记】", account: "开支日记账号",
		primaryHex: "#1363D6", logoPath: "/brand/ExpenseDiary-mail-128.png",
		iconPath: "/brand/ExpenseDiary-icon.svg",
	},
	// 两个外部项目（2026-11 接入 OAuth）：展示名按各自 README/站内名
	//（奇奇岛护照 README 标题是「奇奇岛电子护照」，站内页头与后台标题用「奇奇岛护照」）。
	"EPassportForMikey": {
		name:   "奇奇岛护照",
		prefix: "【奇奇岛护照】", account: "奇奇岛护照账号",
		primaryHex: "#1363D6", logoPath: "/brand/EPassportForMikey-mail-128.png",
		iconPath: "/brand/EPassportForMikey-icon.svg",
	},
	"Shortener": {
		name:   "屑涵短链",
		prefix: "【屑涵短链】", account: "屑涵短链账号",
		primaryHex: "#1363D6", logoPath: "/brand/Shortener-mail-128.png",
		iconPath: "/brand/Shortener-icon.svg",
	},
}

// neutralBrand 是缺省品牌 Auth：SendCodeRequest.app 没给（web 账号台口径）与所有
// 拿不到 app 的发信场合都用它。
var neutralBrand = brand{
	name:   "Auth",
	prefix: "【Auth】", account: " Auth 账户",
	// 中性品牌就是账号台本身：主色取 web 的 --primary #226EEC（白字 4.65:1，
	// 与授权页按钮同色），其余品牌仍用各自压深的 CTA 色。
	primaryHex: "#226EEC", logoPath: "/brand/auth-mail-128.png",
	iconPath: "/brand/auth-icon.svg",
}

// brandFor 按 app 取品牌，空与未知都回 Auth：非法 app 在上游已被 validateApp 挡成
// 400（或来自 JWT aud 白名单），这里不重复报错，兜底中性品牌最稳。
func brandFor(app string) brand {
	if b, ok := brands[app]; ok {
		return b
	}
	return neutralBrand
}

// join 把品牌名与后接的中文连起来：拉丁名（Auth）补一个空格，中文名不补。
// 中英混排的空格规则集中在这里，模板不逐处手写。
func (b brand) join(zh string) string {
	if b.name != "" && b.name[0] < utf8.RuneSelf {
		return b.name + " " + zh
	}
	return b.name + zh
}

// ---- 外壳组件（全站唯一一套）----

// emailFont 是邮件正文的字体栈：Apple 起手，中文字体依次 PingFang / HarmonyOS Sans /
// MiSans，回落 system-ui / Arial。邮件不能嵌字体，栈是客户端自选的。
// 字体名用**单引号**：style 是双引号属性，栈里再出现双引号会把属性在第一个引号处
// 截断（style 只剩 font-family:-apple-system,，后面的字号颜色全丢）——2026-11 重写
// 修掉的存量 bug，TestStyleAttributesAreWellFormed 逐封钉住。
const emailFont = `font-family:-apple-system,'PingFang SC','HarmonyOS Sans','MiSans',system-ui,Arial,sans-serif;`

// 色板与 web 账号台同源（web/src/index.css 的语义 token + 授权页版式）：
// 画布取授权页背景的淡蓝版（邮件不支持 radial-gradient，用纯色近似），
// 卡片纯白 + #E4E4E4 描边 + 14px 圆角，主色沿用 --primary #226EEC，
// 次文 #666666，警示色取 --warning #A64B08。文字对比度均 ≥4.5:1。
const (
	mailCanvas  = "#F1F5FD" // 画布（授权页 auth-bg 的纯色近似）
	mailCard    = "#FFFFFF" // 卡片
	mailInk     = "#111111" // 主文（压白 18.9:1）
	mailSub     = "#666666" // 次文（压白 5.74:1）
	mailHair    = "#E4E4E4" // 描边／分隔线
	mailCodeBox = "#F0F0F0" // 验证码卡底（--muted）
	mailWarn    = "#A64B08" // 警示字（压 #FBF4EC 4.9:1，--warning）
	mailWarnBg  = "#FBF4EC" // 警示底（warning/5%）
	mailWarnBd  = "#E9CDB0" // 警示描边（warning/30%）
)

// ---- 内容块模型：模板只填内容，渲染只此一处 ----

// seg 是正文里的一段文字；href 非空时是内联链接。HTML 版渲染成下划线锚点，
// 纯文本版把句子拼完整后另起一行落「标签：URL」脚注（降级 URL 的家）。
type seg struct{ text, href string }

func plain(s string) seg            { return seg{text: s} }
func linked(label, href string) seg { return seg{text: label, href: href} }

// paraKind 决定段落语气：正文（墨色 16）/ 警示（红 16）/ 次文（灰 13）。
type paraKind int

const (
	pBody paraKind = iota
	pMeta
)

// para 是一段话。segs 顺序即句子顺序，链接嵌在句中。
type para struct {
	kind paraKind
	segs []seg
}

func (p para) renderHTML(b brand) string {
	var sb strings.Builder
	// 两类段落：正文 14px 墨色、「不是你操作」这类安全说明用 12px 次文——同一封信里
	// 只有一处安全说明，不再用彩色提示条把它和正文拉开两套语气。
	var style string
	if p.kind == pMeta {
		style = `margin:0 0 14px;font-size:12px;font-weight:400;line-height:1.6;color:` + mailSub + `;`
	} else {
		style = `margin:0 0 14px;font-size:14px;font-weight:400;line-height:1.65;color:` + mailInk + `;`
	}
	sb.WriteString(`            <p style="` + emailFont + style + `">`)
	for _, sg := range p.segs {
		if sg.href == "" {
			sb.WriteString(html.EscapeString(sg.text))
			continue
		}
		sb.WriteString(`<a href="` + html.EscapeString(sg.href) + `" style="color:` + b.primaryHex + `;text-decoration:underline;">` +
			html.EscapeString(sg.text) + `</a>`)
	}
	sb.WriteString("</p>\n")
	return sb.String()
}

func (p para) renderText() string {
	var sb strings.Builder
	for _, s := range p.segs {
		sb.WriteString(s.text)
	}
	for _, s := range p.segs {
		if s.href != "" {
			sb.WriteString("\n" + s.text + "：" + s.href)
		}
	}
	return sb.String()
}

// codeCard 是验证码卡：大字号 + 字距分组（跨房间可读），下方元信息给时效。
// 码只会是数字，仍过转义（渲染点统一兜底）。
type codeCard struct{ code, expiry string }

func (c codeCard) renderHTML(b brand) string {
	// 码卡第一屏：底色块 + 居中大号等宽数字，时效紧随其下，不再加「验证码」之类的
	// 标签——标题已经说了这是什么（SMTPGrid / OTP UX：码要能被一眼扫到）。
	return `            <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" bgcolor="` + mailCodeBox + `" style="width:100%;background-color:` + mailCodeBox + `;border:1px solid ` + mailHair + `;border-radius:10px;margin:0 0 14px;">
              <tr>
                <td align="center" style="padding:22px 12px 18px;">
                  <div class="code" style="` + emailFont + `margin:0;font-size:32px;font-weight:600;line-height:1.2;letter-spacing:10px;text-indent:10px;text-align:center;color:` + mailInk + `;">` + html.EscapeString(c.code) + `</div>
                  <p style="` + emailFont + `margin:10px 0 0;font-size:12px;font-weight:400;line-height:1.6;color:` + mailSub + `;">` + html.EscapeString(c.expiry) + `</p>
                </td>
              </tr>
            </table>
`
}

func (c codeCard) renderText() string { return c.code + "\n" + c.expiry }

// row 是明细卡里的一行：label 非空渲染成「灰标签 + 墨色值」（设备/项目/时间），
// label 为空是纯文本行（注销范围清单）。纯文本版统一「标签：值」。
type row struct{ label, value string }

// panel 是明细/清单卡（miuix 分组：相关项聚进同一底色块，不靠分隔线切碎正文）。
type panel struct{ rows []row }

func (p panel) renderHTML(_ brand) string {
	// 明细卡与授权页的「当前账号」行同构：描边卡片、无底色、行内「灰标签 + 墨色值」。
	var sb strings.Builder
	sb.WriteString(`            <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="width:100%;border:1px solid ` + mailHair + `;border-radius:10px;margin:0 0 14px;">
              <tr>
                <td style="` + emailFont + `padding:12px 14px;">`)
	for i, r := range p.rows {
		margin := `margin:0 0 6px;`
		if i == len(p.rows)-1 {
			margin = `margin:0;`
		}
		sb.WriteString("\n                  <p style=\"" + emailFont + margin + `font-size:14px;font-weight:400;line-height:1.65;`)
		if r.label == "" {
			sb.WriteString(`color:` + mailSub + `;">` + html.EscapeString(r.value) + `</p>`)
		} else {
			sb.WriteString(`color:` + mailInk + `;"><span style="color:` + mailSub + `;">` +
				html.EscapeString(r.label) + `：</span>` + html.EscapeString(r.value) + `</p>`)
		}
	}
	sb.WriteString(`
                </td>
              </tr>
            </table>
`)
	return sb.String()
}

func (p panel) renderText() string {
	lines := make([]string, 0, len(p.rows))
	for _, r := range p.rows {
		if r.label == "" {
			lines = append(lines, r.value)
		} else {
			lines = append(lines, r.label+"："+r.value)
		}
	}
	return strings.Join(lines, "\n")
}

// cta 是主按钮（bulletproof 形态）：药丸的底色/内边距/高度/白字全落在 <td> 上
// （部分中文邮箱客户端会剥 <a> 内联样式），<a> 只留同款声明作渐进增强 + VML [if mso]
// 兜底。高 48px ≥ HIG 44pt 触控目标；一个 CTA 只配一个动作，按钮下不挂裸链接
// （降级 URL 归 text 部件的 label 行）。
type cta struct{ label, href string }

func (c cta) renderHTML(b brand) string {
	label, href := html.EscapeString(c.label), html.EscapeString(c.href)
	// 按钮与授权页的主按钮同参数：40px 高（≥44pt 触控目标的窄屏档）、8px 圆角、
	// 14px/500 白字、通栏宽度。底色落在 <td>（部分中文客户端会剥 <a> 内联样式），
	// <a> 保留同款声明做渐进增强，VML 只给 Outlook。
	width := 64 + 17*utf8.RuneCountInString(c.label)
	return `            <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="width:100%;margin:0 0 16px;">
              <tr>
                <td align="center" bgcolor="` + b.primaryHex + `" style="background-color:` + b.primaryHex + `;border-radius:8px;height:40px;color:#FFFFFF;">
                  <!--[if mso]>
                  <v:roundrect xmlns:v="urn:schemas-microsoft-com:vml" xmlns:w="urn:schemas-microsoft-com:office:word" href="` + href + `" style="height:40px;v-text-anchor:middle;width:` + strconv.Itoa(width) + `px;" arcsize="20%" stroke="f" fillcolor="` + b.primaryHex + `">
                    <w:anchorlock/>
                    <center style="color:#FFFFFF;font-family:Arial,sans-serif;font-size:14px;">` + label + `</center>
                  </v:roundrect>
                  <![endif]-->
                  <a href="` + href + `" style="` + emailFont + `display:block;line-height:40px;font-size:14px;font-weight:500;color:#FFFFFF;text-decoration:none;">` + label + `</a>
                </td>
              </tr>
            </table>
`
}

func (c cta) renderText() string { return c.label + "\n" + c.href }

// block 是正文里的一个可渲染单元：同一份数据出 HTML 与纯文本两形态。
type block interface {
	renderHTML(b brand) string
	renderText() string
}

// mailBody 是模板与外壳之间的唯一契约。字段顺序**就是**渲染顺序，模板不能自己
// 决定块序——「不是你操作？」这类说明永远在按钮之后，不会一封在上面、一封在下面。
//
//	标题 → 验证码 → 发生了什么 → 明细 → 时效/条件 → 主按钮 → 安全说明 → 次要说明
//
// 没有眉题字段：品牌与页面性质已经由卡片上方的品牌行、卡片里的标题说清。
type mailBody struct {
	title     string  // 主标题（h1；主题行按模板各自的定案另给）
	preheader string  // 收件箱预览行：与主题互补，**不放验证码**
	lead      [][]seg // 事件陈述：一段话一个元素
	code      *codeCard
	details   []row // 明细卡：设备/项目/时间/范围
	note      []seg // 按钮前的事实说明（有效期、下次登录用哪个邮箱）
	action    *cta  // 主按钮；每封最多一个
	security  []seg // 「不是你操作」；恒在按钮之后，没有按钮时收尾
	footnote  []seg // 次要说明（如提醒设置入口）；恒在最后
}

// render 产出 HTML 与纯文本。转义只发生在这里：动态串（邮箱、设备名、邀请人、码）
// 在模板里是原始值，进 HTML 前统一 html.EscapeString；纯文本用原始值。
//
// 版式与 web 授权页一一对应：画布铺底 → 品牌行（32px 标 + 18px 名，居中、下留 24）
// → 卡片（448px 上限、纯白、1px 描边、14px 圆角、24px 内边距）→ 20px 标题 →
// 按上面的固定块序 → 页脚。关键样式全部内联；<style> 只放一段窄屏媒体查询。
func (m mailBody) render(b brand) (htmlBody, text string) {
	var inner strings.Builder
	inner.WriteString(`            <h1 style="` + emailFont + `margin:0 0 16px;font-size:20px;font-weight:600;line-height:1.4;letter-spacing:-0.01em;color:` + mailInk + `;">` +
		html.EscapeString(m.title) + `</h1>
`)
	if m.code != nil {
		inner.WriteString(m.code.renderHTML(b))
	}
	for _, p := range m.lead {
		inner.WriteString(para{segs: p}.renderHTML(b))
	}
	if len(m.details) > 0 {
		inner.WriteString(panel{rows: m.details}.renderHTML(b))
	}
	if len(m.note) > 0 {
		inner.WriteString(para{kind: pMeta, segs: m.note}.renderHTML(b))
	}
	if m.action != nil {
		inner.WriteString(m.action.renderHTML(b))
	}
	if len(m.security) > 0 {
		inner.WriteString(para{kind: pMeta, segs: m.security}.renderHTML(b))
	}
	if len(m.footnote) > 0 {
		inner.WriteString(para{kind: pMeta, segs: m.footnote}.renderHTML(b))
	}

	htmlBody = `<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="light">
<meta name="supported-color-schemes" content="light">
<title>` + html.EscapeString(m.title) + `</title>
<style type="text/css">
@media only screen and (max-width:560px){
.wrap{padding:20px 12px!important;}
.card-pad{padding:20px 18px!important;}
.code{letter-spacing:8px!important;text-indent:8px!important;}
}
</style>
</head>
<body style="margin:0;padding:0;background-color:` + mailCanvas + `;">
<div style="display:none;font-size:1px;line-height:1px;max-height:0;max-width:0;opacity:0;overflow:hidden;mso-hide:all;">` +
		html.EscapeString(m.preheader) + `&#8199;&#65279;&#8199;&#65279;&#8199;&#65279;&#8199;&#65279;&#8199;&#65279;</div>
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" bgcolor="` + mailCanvas + `" style="background-color:` + mailCanvas + `;">
  <tr>
    <td align="center" class="wrap" style="padding:32px 12px;">
      <table role="presentation" cellpadding="0" cellspacing="0" border="0" style="margin:0 0 24px;">
        <tr>
          <td style="padding:0 8px 0 0;vertical-align:middle;"><img src="` + b.logoURL() + `" width="32" height="32" alt="` + html.EscapeString(b.name) + `" border="0" style="display:block;width:32px;height:32px;border:0;background:#F4F6F9;border-radius:8px;"></td>
          <td style="vertical-align:middle;"><span style="` + emailFont + `font-size:18px;font-weight:600;line-height:1.3;letter-spacing:-0.01em;color:` + mailInk + `;">` + html.EscapeString(b.name) + `</span></td>
        </tr>
      </table>
      <table role="presentation" width="448" cellpadding="0" cellspacing="0" border="0" bgcolor="` + mailCard + `" style="width:100%;max-width:448px;background-color:` + mailCard + `;border:1px solid ` + mailHair + `;border-radius:14px;">
        <tr>
          <td class="card-pad" style="padding:24px;">
` + inner.String() + `
          </td>
        </tr>
      </table>
    </td>
  </tr>
</table>
</body>
</html>`

	// 纯文本与 HTML 同序同源：链接在句中保留标签、句后另起一行给完整 URL。
	text = m.title
	if m.code != nil {
		text += "\n\n" + m.code.renderText()
	}
	for _, p := range m.lead {
		text += "\n\n" + para{segs: p}.renderText()
	}
	if len(m.details) > 0 {
		text += "\n\n" + panel{rows: m.details}.renderText()
	}
	if len(m.note) > 0 {
		text += "\n\n" + para{segs: m.note}.renderText()
	}
	if m.action != nil {
		text += "\n\n" + m.action.renderText()
	}
	if len(m.security) > 0 {
		text += "\n\n" + para{segs: m.security}.renderText()
	}
	if len(m.footnote) > 0 {
		text += "\n\n" + para{segs: m.footnote}.renderText()
	}
	return htmlBody, text
}

// mailLog 发信失败要留排障线索：客户端只看到白话，根因（SMTP 会话错误、
// 服务器拒绝码与响应）只在服务端日志。邮箱过 maskEmail 脱敏——日志会进排障链路与备份，
// 全文邮箱是 PII。
var lastMailError atomic.Value // string

func mailLog(err error, purpose, email string) {
	// 错误链可能在 SMTP 5xx 里回显收件地址；状态页读的是这份原文，先遮一次。
	safe := err.Error()
	if email != "" {
		safe = strings.ReplaceAll(safe, email, maskEmail(email))
	}
	lastMailError.Store(safe)
	slog.Error("发送邮件失败", "purpose", purpose, "email", maskEmail(email), "err", safe)
}

// LastMailError 是进程内最近一次发信失败的原文；系统状态页用来定位 SMTP 问题。
func LastMailError() string {
	if v, ok := lastMailError.Load().(string); ok {
		return v
	}
	return ""
}

// safeTime 是通知信里时间戳的统一形态（本地时区，分钟精度够用户对时）。
func safeTime(t time.Time) string { return t.Format("2006-01-02 15:04") }

// codeEmail 拼验证码信（注册 / 找回密码 / 修改密码 / 登录 / 两步验证 / 注销账号 /
// 修改邮箱七类共用）。码卡在标题之后，其余按固定块序：一句用法 → 一句兜底 → 一句安全说明。
// **零链接零 CTA**：OTP 信带链接会教用户在安全邮件里点链接。
func codeEmail(b brand, action, code string) (subject, htmlBody, text string) {
	subject = b.prefix + action + "验证码"
	m := mailBody{
		title:     action + "验证码",
		preheader: action + "验证码 5 分钟内有效，不要转发。",
		code:      &codeCard{code: code, expiry: "5 分钟内有效"},
		lead:      [][]seg{{plain("输入这 6 位验证码，完成" + action + "。")}},
		note:      []seg{plain("同一个邮箱 60 秒内只能发送一次验证码。")},
		security:  []seg{plain("不是你操作？忽略这封邮件——我们不会向你索要验证码。")},
	}
	htmlBody, text = m.render(b)
	return subject, htmlBody, text
}

// changeEmailNoticeEmail 改绑邮箱后的通知信（旧、新邮箱各一封）。
// 旧邮箱那封是安全警报：**零可点链接**，下一步只用文字说清。
func changeEmailNoticeEmail(b brand, toNew bool, oldEmail, newEmail string) (subject, htmlBody, text string) {
	if toNew {
		subject = b.prefix + "新邮箱已绑定"
		m := mailBody{
			title:     "新邮箱已绑定",
			preheader: "新邮箱已绑定，下次登录使用新邮箱。",
			lead:      [][]seg{{plain(newEmail + " 已成为" + b.account + "的绑定邮箱（原绑定邮箱 " + oldEmail + "），自 " + safeTime(time.Now()) + " 起生效，该账号的验证码会发到这里。下次登录请使用新邮箱。")}},
			action:    &cta{label: "管理账号", href: accountURL},
			security:  []seg{plain("不是你操作？立即联系管理员。")},
		}
		htmlBody, text = m.render(b)
		return subject, htmlBody, text
	}
	subject = b.prefix + "绑定邮箱已更换"
	m := mailBody{
		title:     "绑定邮箱已更换",
		preheader: "你的绑定邮箱已更换。不是你操作？立即修改密码并联系管理员。",
		lead:      [][]seg{{plain("你的账号绑定邮箱已于 " + safeTime(time.Now()) + " 由 " + oldEmail + " 改为 " + newEmail + "。")}},
		security:  []seg{plain("不是你操作？立即修改密码并联系管理员；也可用「找回密码」自助重置。")},
	}
	htmlBody, text = m.render(b)
	return subject, htmlBody, text
}

// passwordResetNoticeEmail 管理员重置密码的通知信：事件 + 时效 + 一个按钮 + 安全说明。
func passwordResetNoticeEmail(b brand, setupURL string) (subject, htmlBody, text string) {
	subject = b.prefix + "密码已被重置"
	m := mailBody{
		title:     "你的密码已被重置",
		preheader: "你的密码已被管理员重置，请在 1 小时内设置新密码。",
		lead:      [][]seg{{plain("管理员已于 " + safeTime(time.Now()) + " 重置了你的密码，旧密码立即失效，其他设备已退出登录。")}},
		note:      []seg{plain("下面的链接 1 小时内有效，只能用一次。")},
		action:    &cta{label: "设置新密码", href: setupURL},
		security:  []seg{plain("不是你操作？联系管理员。")},
	}
	htmlBody, text = m.render(b)
	return subject, htmlBody, text
}

// passwordChangedNoticeEmail 自助改密成功后的确认信：时间 + 「本人无需操作」+
// 会话范围 + 两个自查入口 + 账号台按钮。**不含任何密码字段**。
func passwordChangedNoticeEmail(b brand, at time.Time) (subject, htmlBody, text string) {
	const securityURL, sessionsURL = siteBase + "/web/console/security", siteBase + "/web/console/sessions"
	subject = b.prefix + "密码已修改"
	lead := "你的账号密码已于 " + safeTime(at) + " 修改成功。"
	m := mailBody{
		title:     "密码已修改",
		preheader: lead + "如果是你本人操作，无需任何操作。",
		lead: [][]seg{
			{plain(lead)},
			{plain("如果是你本人操作，无需任何操作。")},
			{plain("其他设备上的登录已全部退出，当前设备保持登录。")},
		},
		action: &cta{label: "管理账号", href: accountURL},
		security: []seg{
			plain("如果不是你，立即"),
			linked("修改密码", securityURL),
			plain("并"),
			linked("审查登录设备", sessionsURL),
			plain("。"),
		},
	}
	htmlBody, text = m.render(b)
	return subject, htmlBody, text
}

// recoveryCodesChangedEmail 恢复码重生成通知：旧码整组作废，必须让用户知道。
func recoveryCodesChangedEmail(b brand, at time.Time) (subject, htmlBody, text string) {
	subject = b.prefix + "恢复码已重新生成"
	lead := "你的两步验证恢复码已于 " + safeTime(at) + " 重新生成，旧的一组已全部作废。"
	m := mailBody{
		title:     "恢复码已重新生成",
		preheader: lead,
		lead:      [][]seg{{plain(lead)}},
		action:    &cta{label: "安全设置", href: siteBase + "/web/console/security"},
		security:  []seg{plain("不是你操作？立即修改密码并检查登录设备。")},
	}
	htmlBody, text = m.render(b)
	return subject, htmlBody, text
}

// mfaDisabledNoticeEmail 是关闭两步验证后的确认信：关闭是削弱保护的动作，必须留痕。
func mfaDisabledNoticeEmail(b brand, at time.Time) (subject, htmlBody, text string) {
	subject = b.prefix + "两步验证已关闭"
	lead := "你的账号于 " + safeTime(at) + " 关闭了两步验证；Passkey 等其他登录方式不受影响。"
	m := mailBody{
		title:     "两步验证已关闭",
		preheader: lead,
		lead:      [][]seg{{plain(lead)}},
		action:    &cta{label: "安全设置", href: siteBase + "/web/console/security"},
		security:  []seg{plain("不是你操作？立即修改密码并重新开启两步验证。")},
	}
	htmlBody, text = m.render(b)
	return subject, htmlBody, text
}

// passkeyChangedNoticeEmail 是 Passkey 增删后的安全通知：只报名称与时间，不带凭证 ID。
func passkeyChangedNoticeEmail(b brand, added bool, name string, at time.Time) (subject, htmlBody, text string) {
	action := "添加"
	if !added {
		action = "删除"
	}
	subject = b.prefix + "Passkey 已" + action
	lead := "你的账号于 " + safeTime(at) + " " + action + "了一个 Passkey（" + name + "）。"
	m := mailBody{
		title:     "Passkey 已" + action,
		preheader: lead,
		lead:      [][]seg{{plain(lead)}},
		action:    &cta{label: "管理 Passkey", href: siteBase + "/web/console/passkeys"},
		security:  []seg{plain("不是你操作？立即修改密码并联系管理员。")},
	}
	htmlBody, text = m.render(b)
	return subject, htmlBody, text
}

// smtpTestEmail 是配置中心「发送测试邮件」用的最小邮件：只验证 SMTP 链路。
func smtpTestEmail(b brand) (subject, htmlBody, text string) {
	subject = b.prefix + "SMTP 测试"
	m := mailBody{
		title:     "SMTP 配置可用",
		preheader: "收到这封信说明 Auth 的 SMTP 发信链路正常。",
		lead:      [][]seg{{plain("这是一封测试邮件，发送时间 " + safeTime(time.Now()) + "。收到它说明发信凭据与网络均正常，无需回复。")}},
	}
	htmlBody, text = m.render(b)
	return subject, htmlBody, text
}

// mfaResetNoticeEmail 是管理员重置 MFA 后的通知信：只报事实与下一步，不带操作者/uid。
func mfaResetNoticeEmail(b brand, at time.Time) (subject, htmlBody, text string) {
	subject = b.prefix + "两步验证已被重置"
	lead := "管理员已于 " + safeTime(at) + " 重置了你的两步验证与 Passkey。若尚未设置密码，联系管理员。"
	m := mailBody{
		title:     "两步验证已被重置",
		preheader: lead,
		lead:      [][]seg{{plain(lead)}},
		action:    &cta{label: "重新绑定", href: siteBase + "/web/console/security"},
		security:  []seg{plain("不是你操作？立即联系管理员并修改密码。")},
	}
	htmlBody, text = m.render(b)
	return subject, htmlBody, text
}

// deleteRequestEmail 注销申请的确认信：执行时间 + 删除范围 + 撤销入口。
func deleteRequestEmail(b brand, cancelURL string, dueAt time.Time) (subject, htmlBody, text string) {
	due := safeTime(dueAt)
	subject = b.prefix + "注销申请已提交，将于 " + due + " 执行"
	m := mailBody{
		title:     "注销申请已提交",
		preheader: "注销将于 " + due + " 执行，在此之前可以撤销。",
		lead:      [][]seg{{plain("我们已收到你注销账号的申请，将于 " + due + " 执行。")}},
		details: []row{
			{value: "注销后将执行："},
			{value: "· 退出全部设备的登录"},
			{value: "· 注销你在本服务下接入的全部项目"},
			{value: "· 清空所有项目的数据（不可恢复）"},
		},
		action:   &cta{label: "撤销注销", href: cancelURL},
		security: []seg{plain("不是你操作？撤销注销，并联系管理员。")},
	}
	htmlBody, text = m.render(b)
	return subject, htmlBody, text
}

// deleteCancelledEmail 注销已撤销的通知信：事实 + 安心句 + 非本人怎么办。
func deleteCancelledEmail(b brand) (subject, htmlBody, text string) {
	subject = b.prefix + "注销已撤销"
	m := mailBody{
		title:     "注销已撤销",
		preheader: "注销申请已撤销，账号可正常登录。",
		lead:      [][]seg{{plain("你的账号注销申请已撤销，账号可正常登录。")}},
		action:    &cta{label: "管理账号", href: accountURL},
		security:  []seg{plain("不是你操作？立即修改密码并检查登录设备。")},
	}
	htmlBody, text = m.render(b)
	return subject, htmlBody, text
}

// deleteDoneEmail 注销完成的通知信：只陈述结果，**无任何链接**（账号已不存在）。
func deleteDoneEmail(b brand) (subject, htmlBody, text string) {
	subject = b.prefix + "注销已完成"
	const fact = "本服务账号数据已删除，无法恢复；各项目数据按注销结果清除。"
	m := mailBody{
		title:     "账号已注销",
		preheader: fact,
		lead:      [][]seg{{plain(fact)}},
	}
	htmlBody, text = m.render(b)
	return subject, htmlBody, text
}

// adminChangeEmailNoticeEmail 管理员更换邮箱的通知信（新旧邮箱各一封），品牌恒中性 Auth。
// 旧邮箱那封是安全警报（零可点链接）；新邮箱那封是使用指引。
func adminChangeEmailNoticeEmail(b brand, toNew bool, oldEmail, newEmail string) (subject, htmlBody, text string) {
	if toNew {
		subject = b.prefix + "新邮箱已生效"
		m := mailBody{
			title:     "新邮箱已成为登录邮箱",
			preheader: "新邮箱已生效，下次登录使用新邮箱。",
			lead:      [][]seg{{plain(newEmail + " 已成为" + b.account + "的登录邮箱（由管理员设置，原登录邮箱 " + oldEmail + "），该账号的验证码会发到这里。下次登录请使用新邮箱。")}},
			action:    &cta{label: "管理账号", href: accountURL},
			security:  []seg{plain("不是你本人的操作？联系管理员。")},
		}
		htmlBody, text = m.render(b)
		return subject, htmlBody, text
	}
	subject = b.prefix + "登录邮箱已被管理员更换"
	m := mailBody{
		title:     "登录邮箱已被管理员更换",
		preheader: "登录邮箱已被管理员更换。不是你本人的操作？立即修改密码并联系管理员。",
		lead:      [][]seg{{plain("你的账号登录邮箱已于 " + safeTime(time.Now()) + " 由管理员从 " + oldEmail + " 更换为 " + newEmail + "，验证码将发往新邮箱。")}},
		security:  []seg{plain("不是你本人的操作？立即修改密码并联系管理员。")},
	}
	htmlBody, text = m.render(b)
	return subject, htmlBody, text
}

// loginNotifyEmail 新设备登录提醒：事件 + 安心句 → 明细 → 审查设备按钮 → 安全说明 →
// 提醒设置。**不带 IP**（设备名才是用户能对号的凭据）。
func loginNotifyEmail(b brand, device, appLabel string, at time.Time) (subject, htmlBody, text string) {
	subject = b.prefix + "新设备登录提醒"
	securityURL, sessionsURL := siteBase+"/web/console/security", siteBase+"/web/console/sessions"
	const reassure = "如果是你本人，无需任何操作。"
	m := mailBody{
		title:     "检测到新设备登录",
		preheader: "检测到新设备登录（" + device + "）。" + reassure,
		lead: [][]seg{
			{plain("你的账号刚刚在一台新设备上登录。")},
			{plain(reassure)},
		},
		details: []row{
			{label: "设备", value: device},
			{label: "项目", value: appLabel},
			{label: "时间", value: safeTime(at)},
		},
		action: &cta{label: "审查登录设备", href: sessionsURL},
		security: []seg{
			plain("如果不是你，立即"),
			linked("修改密码", securityURL),
			plain("。"),
		},
		footnote: []seg{
			plain("登录提醒可在"),
			linked("账号设置", accountURL),
			plain("中调整。"),
		},
	}
	htmlBody, text = m.render(b)
	return subject, htmlBody, text
}

// loginIPNotifyEmail 新地点登录提醒：与新设备信同序，只换判断依据。
func loginIPNotifyEmail(b brand, device, appLabel, ip string, at time.Time) (subject, htmlBody, text string) {
	subject = b.prefix + "新地点登录提醒"
	securityURL, sessionsURL := siteBase+"/web/console/security", siteBase+"/web/console/sessions"
	const reassure = "如果是你本人（换了网络、开了 VPN），无需任何操作。"
	m := mailBody{
		title:     "检测到新地点登录",
		preheader: "检测到新地点登录（" + ip + "）。" + reassure,
		lead: [][]seg{
			{plain("你的账号刚刚从一个以前没见过的 IP 地址登录。")},
			{plain(reassure)},
		},
		details: []row{
			{label: "设备", value: device},
			{label: "项目", value: appLabel},
			{label: "IP", value: ip},
			{label: "时间", value: safeTime(at)},
		},
		action: &cta{label: "审查登录设备", href: sessionsURL},
		security: []seg{
			plain("如果不是你，立即"),
			linked("修改密码", securityURL),
			plain("。"),
		},
		footnote: []seg{
			plain("登录提醒可在"),
			linked("账号设置", accountURL),
			plain("中调整。"),
		},
	}
	htmlBody, text = m.render(b)
	return subject, htmlBody, text
}

// inviteEmail 邀请建号的链接信：谁邀请、做什么、链接何时失效、单 CTA。
func inviteEmail(b brand, inviteURL, inviter string, expiresAt time.Time) (subject, htmlBody, text string) {
	subject = b.prefix + "邀请你创建账号"
	if inviter == "" {
		inviter = "一位管理员"
	}
	lead := inviter + " 邀请你创建账号。设置密码后即可完成创建并直接登录。"
	m := mailBody{
		title:     "邀请你创建账号",
		preheader: inviter + " 邀请你创建账号，链接 24 小时内有效。",
		lead:      [][]seg{{plain(lead)}},
		note:      []seg{plain("此链接 24 小时内有效（" + safeTime(expiresAt) + " 前）；链接被使用、撤销或过期后即失效。")},
		action:    &cta{label: "设置密码并加入", href: inviteURL},
		security:  []seg{plain("不是你本人的邀请？忽略这封邮件即可，不会有任何变化。")},
	}
	htmlBody, text = m.render(b)
	return subject, htmlBody, text
}

// maskEmail 遮掉本地名、保留域名：`u@b.com` → `u***@b.com`。
// 域名留着是因为它本身就是排障线索（拼错域名、企业邮箱拒收都只看域名）。
func maskEmail(email string) string {
	local, domain, ok := strings.Cut(email, "@")
	if !ok || local == "" || domain == "" {
		return "***"
	}
	return string([]rune(local)[:1]) + "***@" + domain
}
