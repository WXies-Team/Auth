use super::*;
use lettre::{
    AsyncSmtpTransport, AsyncTransport, Tokio1Executor, message::MultiPart,
    transport::smtp::authentication::Credentials,
};
use sqlx::MySqlPool;

static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
pub(crate) fn last_mail_error() -> String {
    LAST.lock().unwrap().clone()
}
pub(crate) async fn send(pool: &MySqlPool, to: &str, msg: Message) -> Result<()> {
    let result = deliver(pool, to, msg).await;
    *LAST.lock().unwrap() = result
        .as_ref()
        .err()
        .map(|e| e.message.clone())
        .unwrap_or_default();
    result
}
async fn deliver(pool: &MySqlPool, to: &str, msg: Message) -> Result<()> {
    let cfg=sqlx::query_as::<_,(String,String)>("SELECT `key`,value FROM app_config WHERE `key` IN ('mail_smtp_host','mail_smtp_port','mail_smtp_user','mail_smtp_pass')")
        .fetch_all(pool).await?.into_iter().collect::<std::collections::HashMap<_,_>>();
    let fail = || Error::unavailable("邮件发送失败，请稍后重试");
    let get = |k: &str| cfg.get(k).filter(|v| !v.is_empty()).ok_or_else(fail);
    let user = get("mail_smtp_user")?;
    let email = lettre::Message::builder()
        .from(user.parse().map_err(|_| fail())?)
        .to(to.parse().map_err(|_| Error::bad("邮箱地址无效"))?)
        .subject(msg.subject)
        .multipart(MultiPart::alternative_plain_html(msg.text, msg.html))
        .map_err(|_| fail())?;
    let smtp = AsyncSmtpTransport::<Tokio1Executor>::relay(get("mail_smtp_host")?)
        .map_err(|_| fail())?
        .port(get("mail_smtp_port")?.parse().map_err(|_| fail())?)
        .credentials(Credentials::new(
            user.clone(),
            get("mail_smtp_pass")?.clone(),
        ))
        .build();
    tokio::time::timeout(std::time::Duration::from_secs(15), smtp.send(email))
        .await
        .map_err(|_| fail())?
        .map_err(|_| fail())?;
    Ok(())
}
