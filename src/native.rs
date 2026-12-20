use super::*;
use serde_json::json;

fn fingerprints(raw: &str) -> std::io::Result<Vec<String>> {
    if raw.trim().is_empty() {
        return Ok(vec![]);
    }
    raw.split(',')
        .map(|s| {
            let value = s.trim().replace(':', "").to_ascii_uppercase();
            if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(std::io::Error::other(
                    "Android 签名证书 SHA-256 指纹格式无效",
                ));
            }
            Ok((0..64)
                .step_by(2)
                .map(|i| &value[i..i + 2])
                .collect::<Vec<_>>()
                .join(":"))
        })
        .collect()
}

pub(super) fn routes() -> std::io::Result<Router<App>> {
    let mut router = Router::new();
    let mut links = vec![];
    for (app, package, key) in [
        (
            "ExpenseDiary",
            "cn.horatio.expensediary",
            "EXPENSE_ANDROID_CERT_SHA256",
        ),
        (
            "CalorieDiary",
            "cn.horatio.caloriediary",
            "CALORIE_ANDROID_CERT_SHA256",
        ),
    ] {
        let certs = fingerprints(&std::env::var(key).unwrap_or_default())?;
        if !certs.is_empty() {
            links.push(json!({"relation":["delegate_permission/common.handle_all_urls"],"target":{"namespace":"android_app","package_name":package,"sha256_cert_fingerprints":certs}}));
        }
        for platform in ["desktop", "android", "ios"] {
            router = router.route(&format!("/native/{app}/{platform}/callback"), get(spa));
        }
    }
    Ok(router.route(
        "/.well-known/assetlinks.json",
        get(move || async move { Json(links) }),
    ))
}

#[test]
fn signing_certificates_are_per_app() {
    let raw = "ab".repeat(32);
    let cert = "AB:".repeat(32).trim_end_matches(':').to_string();
    assert_eq!(
        fingerprints(&format!("{raw},{cert}")).unwrap(),
        [cert.clone(), cert]
    );
    assert!(fingerprints("").unwrap().is_empty());
    assert!(fingerprints("placeholder").is_err());
}
