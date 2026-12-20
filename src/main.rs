use std::{env, io, net::SocketAddr, time::Duration};

use sqlx::mysql::MySqlPoolOptions;
use tokio::{
    net::TcpListener,
    signal::unix::{SignalKind, signal},
};

#[tokio::main]
async fn main() -> io::Result<()> {
    let addr = bind_address(env::var("BIND_ADDR").as_deref().unwrap_or("127.0.0.1:8868"))?;
    let dsn = env::var("MYSQL_DSN").map_err(|_| io::Error::other("缺少 MYSQL_DSN"))?;
    let pool = MySqlPoolOptions::new()
        .max_connections(8)
        .acquire_timeout(Duration::from_secs(2))
        .connect(&dsn)
        .await
        .map_err(|_| io::Error::other("数据库连接失败，请检查 MYSQL_DSN（mysql:// URL）"))?;
    let pem = std::fs::read_to_string(
        env::var("OIDC_SIGNING_KEY_FILE")
            .map_err(|_| io::Error::other("缺少 OIDC_SIGNING_KEY_FILE"))?,
    )?;
    let (public, internal) = auth_server::routers(
        pool.clone(),
        &pem,
        env::var("INTERNAL_HOOK_TOKEN").unwrap_or_default(),
        env::var("AUTH_UI_DIR")
            .unwrap_or_else(|_| "internal/ui".into())
            .into(),
        &env::var("JWT_SECRET").unwrap_or_default(),
        &env::var("TOTP_ENC_KEY").unwrap_or_default(),
    )?;
    let listener = TcpListener::bind(addr).await?;
    let private = TcpListener::bind("127.0.0.1:8869").await?;
    let mut term = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let (stop, mut rx) = tokio::sync::watch::channel(false);
    let mut rx2 = rx.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = term.recv() => (),
            _ = interrupt.recv() => (),
        }
        stop.send_replace(true);
    });
    tokio::try_join!(
        axum::serve(listener, public).with_graceful_shutdown(async move {
            let _ = rx.changed().await;
        }),
        axum::serve(private, internal).with_graceful_shutdown(async move {
            let _ = rx2.changed().await;
        })
    )?;
    pool.close().await;
    Ok(())
}

fn bind_address(raw: &str) -> io::Result<SocketAddr> {
    raw.parse::<SocketAddr>()
        .ok()
        .filter(|addr| addr.ip() == std::net::Ipv4Addr::LOCALHOST)
        .ok_or_else(|| io::Error::other("BIND_ADDR 必须使用 127.0.0.1:端口"))
}

#[test]
fn only_bind_localhost() {
    assert!(bind_address("127.0.0.1:8868").is_ok());
    for value in ["0.0.0.0:8868", "[::]:8868", "localhost", ""] {
        assert!(bind_address(value).is_err());
    }
}
