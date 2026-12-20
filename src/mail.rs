//! 邮件模板、管理预览与投递。预览只渲染固定示例，不生成有效凭据。
mod delivery;
mod login;
mod render;

use crate::{App, Error, Result, User};
use axum::{Json, Router, extract::Query, routing::get};
pub(crate) use delivery::last_mail_error;
pub(crate) use delivery::send;
use render::Body;
pub(crate) fn name(app: &str) -> &'static str {
    render::brand(app).1
}
pub(crate) fn deletion(link: &str) -> Message {
    Body::new("Auth", "已申请注销账号", "7 天内可撤销注销申请。")
        .subject("账号注销申请确认")
        .paragraph("7 天后将永久删除账号和关联日记数据。期间重新登录或通过以下链接可撤销申请。")
        .action("撤销注销申请", link)
        .finish()
}
pub(crate) fn deletion_cancelled() -> Message {
    Body::new("Auth", "注销申请已撤销", "账号与数据均已保留。")
        .subject("账号注销已撤销")
        .paragraph("你的注销申请已撤销，账号与已接入应用中的数据均已保留。")
        .note("如果不是你本人操作，请立即修改密码并检查登录会话。")
        .finish()
}
pub(crate) fn deletion_done() -> Message {
    Body::new("Auth", "账号已注销", "账号与关联数据已删除。")
        .subject("账号已注销")
        .paragraph("你的账号与关联应用数据已完成删除。此邮箱不再关联 Auth 账号。")
        .finish()
}
pub(crate) fn password_changed(when: &str) -> Message {
    Body::new("Auth", "密码已修改", "你的账号密码刚刚被修改。")
        .subject("密码已修改")
        .paragraph("你的账号密码刚刚被修改，其他设备的登录会话已失效。")
        .details(&[("时间", when)])
        .note("如果不是你本人操作，请立即通过找回密码重置密码并检查登录会话。")
        .finish()
}
pub(crate) fn email_changed(app: &str, old: &str, new: &str, to_new: bool, admin: bool) -> Message {
    let title = if admin {
        if to_new {
            "管理员已将账号邮箱更换为此地址"
        } else {
            "管理员已更换你的账号邮箱"
        }
    } else if to_new {
        "账号邮箱已更换为此地址"
    } else {
        "账号邮箱已被更换"
    };
    Body::new(app, title, "账号邮箱刚刚发生变化。")
        .subject(title)
        .paragraph("你的账号登录邮箱刚刚发生变化。")
        .details(&[("原邮箱", old), ("新邮箱", new)])
        .note("如果不是你本人或管理员操作，请立即联系管理员并检查登录会话。")
        .finish()
}
pub(crate) async fn best_effort(pool: &sqlx::MySqlPool, to: &str, msg: Message) {
    if let Err(err) = send(pool, to, msg).await {
        eprintln!("邮件发送失败（{}）", err.status);
    }
}
pub(crate) async fn password_changed_best_effort(pool: &sqlx::MySqlPool, to: &str) {
    let when = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
    best_effort(pool, to, password_changed(&when)).await;
}
pub(crate) async fn email_changed_best_effort(
    pool: &sqlx::MySqlPool,
    app: &str,
    old: &str,
    new: &str,
) {
    best_effort(pool, old, email_changed(app, old, new, false, false)).await;
    best_effort(pool, new, email_changed(app, old, new, true, false)).await;
}
pub(crate) async fn admin_email_changed_best_effort(pool: &sqlx::MySqlPool, old: &str, new: &str) {
    best_effort(pool, old, email_changed("", old, new, false, true)).await;
    best_effort(pool, new, email_changed("", old, new, true, true)).await;
}
pub(crate) use login::notify_login;

#[derive(serde::Serialize)]
pub struct Message {
    pub subject: String,
    pub text: String,
    pub html: String,
}

#[derive(Clone, Copy)]
pub enum Purpose {
    Register,
    Login,
    SecondFactor,
    ResetPassword,
    ChangePassword,
    ChangeEmail,
    DeleteAccount,
}

impl Purpose {
    fn label(self) -> &'static str {
        match self {
            Self::Register => "注册",
            Self::Login => "登录",
            Self::SecondFactor => "两步验证",
            Self::ResetPassword => "找回密码",
            Self::ChangePassword => "修改密码",
            Self::ChangeEmail => "修改邮箱",
            Self::DeleteAccount => "注销账号",
        }
    }
}

/// 只有登记的品牌、固定用途和六位 ASCII 数字可以进入模板。
pub fn verification(app: &str, purpose: Purpose, code: &str) -> Option<Message> {
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let action = purpose.label();
    let title = format!("{action}验证码");
    Some(
        Body::new(app, &title, &format!("{title} 5 分钟内有效，不要转发。"))
            .code(code)
            .paragraph(&format!("输入这 6 位验证码，完成{action}。"))
            .note("同一个邮箱 60 秒内只能发送一次验证码。")
            .note("不是你操作？忽略这封邮件——我们不会向你索要验证码。")
            .finish(),
    )
}

#[derive(serde::Deserialize)]
struct Preview {
    app: String,
    purpose: String,
}

impl Preview {
    fn render(&self) -> Result<Message> {
        if !render::BRANDS.iter().any(|&(key, _)| key == self.app) {
            return Err(Error::bad("不支持的应用"));
        }
        let purpose = match self.purpose.as_str() {
            "register" => Purpose::Register,
            "login" => Purpose::Login,
            "reset" => Purpose::ResetPassword,
            "login_2fa" => Purpose::SecondFactor,
            "delete" => Purpose::DeleteAccount,
            "change" => Purpose::ChangePassword,
            "email_change" => Purpose::ChangeEmail,
            _ => return Err(Error::bad("不支持的验证码用途")),
        };
        verification(&self.app, purpose, "012345").ok_or_else(|| Error::bad("验证码格式错误"))
    }
}

async fn preview(user: User, Query(query): Query<Preview>) -> Result<Json<Message>> {
    if user.role != "super" || !user.mfa || !user.verified_mfa || user.impersonator_uid != 0 {
        return Err(Error::forbidden("需要超级管理员权限和两步验证"));
    }
    user.strong()?;
    query.render().map(Json)
}

pub(crate) fn routes() -> Router<App> {
    Router::new().route("/admin/mail/preview", get(preview))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_copyable_and_not_in_the_subject_or_preheader() {
        for app in [
            "Auth",
            "ExpenseDiary",
            "CalorieDiary",
            "Shortener",
            "EPassportForMikey",
        ] {
            let message = verification(app, Purpose::Login, "012345").unwrap();
            assert!(!message.subject.contains("012345"));
            assert!(
                !message
                    .html
                    .split("</div>")
                    .next()
                    .unwrap()
                    .contains("012345")
            );
            assert_eq!(message.text.matches("012345").count(), 1);
            assert_eq!(message.html.matches("012345").count(), 1);
            assert!(!message.html.contains("href="));
            let logo = if app == "Auth" { "auth" } else { app };
            assert!(
                message
                    .html
                    .contains(&format!("/brand/{logo}-mail-128.png"))
            );
        }
    }

    #[test]
    fn rejects_invalid_codes_and_never_interpolates_unknown_brands() {
        for code in ["", "12345", "1234567", "12<34>", "１２３４５６"] {
            assert!(verification("", Purpose::Login, code).is_none());
        }
        let message = verification("<test>", Purpose::ChangeEmail, "012345").unwrap();
        assert_eq!(message.subject, "【Auth】修改邮箱验证码");
        assert!(!message.html.contains("<test>"));
    }
}
