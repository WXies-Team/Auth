use super::Message;
use std::fmt::Write;

pub(super) const BRANDS: [(&str, &str); 5] = [
    ("Auth", "Auth"),
    ("ExpenseDiary", "开支日记"),
    ("CalorieDiary", "热量日记"),
    ("Shortener", "屑涵短链"),
    ("EPassportForMikey", "奇奇岛护照"),
];

pub(super) fn brand(app: &str) -> (&'static str, &'static str) {
    BRANDS
        .into_iter()
        .find(|&(id, _)| id == app)
        .unwrap_or(BRANDS[0])
}

fn escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub(super) struct Body {
    name: &'static str,
    logo: &'static str,
    color: &'static str,
    title: String,
    preheader: String,
    subject: String,
    text: String,
    html: String,
}

impl Body {
    pub(super) fn new(app: &str, title: &str, preheader: &str) -> Self {
        let (key, name) = brand(app);
        Self {
            name,
            logo: if key == "Auth" { "auth" } else { key },
            color: if key == "Auth" { "#226EEC" } else { "#1363D6" },
            title: escape(title),
            preheader: escape(preheader),
            subject: title.into(),
            text: title.into(),
            html: String::new(),
        }
    }

    pub(super) fn subject(mut self, subject: &str) -> Self {
        self.subject = subject.into();
        self
    }

    pub(super) fn code(mut self, code: &str) -> Self {
        let expiry = "5 分钟内有效";
        write!(self.text, "\n\n{code}\n{expiry}").unwrap();
        write!(self.html, r##"<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" bgcolor="#F0F0F0" style="border:1px solid #E4E4E4;border-radius:8px;margin:0 0 16px">
<tr><td align="center" style="padding:16px 12px">
<div class="code" style="font:bold 24px/32px monospace;letter-spacing:8px;text-indent:8px">{}</div>
<p style="margin:8px 0 0;font-size:12px;color:#666666">{expiry}</p>
</td></tr></table>"##, escape(code)).unwrap();
        self
    }

    pub(super) fn paragraph(mut self, text: &str) -> Self {
        write!(self.text, "\n\n{text}").unwrap();
        write!(
            self.html,
            r#"<p style="margin:0 0 16px;font-size:14px;line-height:20px;color:#111111">{}</p>"#,
            escape(text)
        )
        .unwrap();
        self
    }

    pub(super) fn note(self, text: &str) -> Self {
        self.linked_note(&[(text, "")])
    }

    pub(super) fn linked_note(mut self, parts: &[(&str, &'static str)]) -> Self {
        self.text.push_str("\n\n");
        self.html.push_str(
            r#"<p style="margin:0 0 12px;font-size:12px;line-height:20px;color:#666666">"#,
        );
        for &(text, href) in parts {
            self.text.push_str(text);
            if href.is_empty() {
                self.html.push_str(&escape(text));
            } else {
                write!(
                    self.html,
                    r#"<a href="{}" style="color:{};text-decoration:underline">{}</a>"#,
                    escape(href),
                    self.color,
                    escape(text)
                )
                .unwrap();
            }
        }
        self.html.push_str("</p>");
        for &(label, href) in parts {
            if !href.is_empty() {
                write!(self.text, "\n{label}：{href}").unwrap();
            }
        }
        self
    }

    pub(super) fn details(mut self, rows: &[(&str, &str)]) -> Self {
        self.html.push_str(r#"<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="border:1px solid #E4E4E4;border-radius:8px;margin:0 0 16px"><tr><td style="padding:12px 16px">"#);
        self.text.push('\n');
        for &(label, value) in rows {
            let label = if label.is_empty() {
                String::new()
            } else {
                format!("{label}：")
            };
            write!(self.text, "\n{label}{value}").unwrap();
            write!(self.html, r#"<p style="margin:4px 0;font-size:14px;line-height:20px"><span style="color:#666666">{}</span>{}</p>"#, escape(&label), escape(value)).unwrap();
        }
        self.html.push_str("</td></tr></table>");
        self
    }

    pub(super) fn action(mut self, label: &str, href: &str) -> Self {
        write!(self.text, "\n\n{label}\n{href}").unwrap();
        let color = self.color;
        let width = 64 + 17 * label.chars().count();
        let (href, label) = (escape(href), escape(label));
        write!(self.html, r#"<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="margin:0 0 16px">
<tr><td align="center" bgcolor="{color}" style="background-color:{color};border-radius:8px;height:40px;color:#FFFFFF">
<!--[if mso]><v:roundrect xmlns:v="urn:schemas-microsoft-com:vml" xmlns:w="urn:schemas-microsoft-com:office:word" href="{href}" style="height:40px;v-text-anchor:middle;width:{width}px" arcsize="20%" stroke="f" fillcolor="{color}"><w:anchorlock/><center style="color:#FFFFFF;font-size:14px">{label}</center></v:roundrect><![endif]-->
<!--[if !mso]><!--><a href="{href}" style="display:block;line-height:40px;font-size:14px;font-weight:500;color:#FFFFFF;text-decoration:none">{label}</a><!--<![endif]-->
</td></tr></table>"#).unwrap();
        self
    }

    pub(super) fn finish(self) -> Message {
        Message {
            subject: format!("【{}】{}", self.name, self.subject),
            text: self.text,
            html: format!(
                include_str!("layout.html"),
                title = self.title,
                preheader = self.preheader,
                logo = self.logo,
                brand = self.name,
                content = self.html
            ),
        }
    }
}
