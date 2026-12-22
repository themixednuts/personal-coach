//! Pairing and tokens, through the same middleware and paths the real server uses.

use axum::{
    body::{Body, to_bytes},
    http::Request,
    middleware::from_fn_with_state,
};
use coach_core::devices::UNAUTHORIZED;
use serde_json::Value;
use tower::ServiceExt;

use super::*;
use crate::auth::{self, INTERNAL_TOKEN_HEADER};
use crate::foods::tests::temp_db;

const SECRET: &str = "web-and-server-secret";

struct World {
    app: Router,
    db: CoachDb,
    path: std::path::PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn world(name: &str, internal: Option<&str>) -> World {
    let (db, path) = temp_db(name);
    let access = Access::new(db.clone(), internal);
    let app = Router::new()
        .nest("/v1/goals", crate::goals::routes(db.clone()))
        .nest("/v1/devices", routes(db.clone(), &access))
        .layer(from_fn_with_state(access, auth::authenticate));
    World { app, db, path }
}

impl World {
    async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> (u16, Value, HeaderMap) {
        let mut request = Request::builder().method(method).uri(path);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = match body {
            Some(body) => request
                .header("content-type", "application/json")
                .body(Body::from(body.to_string())),
            None => request.body(Body::empty()),
        }
        .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();

        let (parts, body) = response.into_parts();
        let bytes = to_bytes(body, usize::MAX).await.unwrap();
        (
            parts.status.as_u16(),
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            parts.headers,
        )
    }

    async fn owner(&self, method: &str, path: &str) -> (u16, Value) {
        let (status, body, _) = self
            .send(method, path, &[(INTERNAL_TOKEN_HEADER, SECRET)], None)
            .await;
        (status, body)
    }

    async fn device(&self, token: &str, method: &str, path: &str) -> (u16, Value) {
        let bearer = format!("Bearer {token}");
        let (status, body, _) = self
            .send(method, path, &[("authorization", &bearer)], None)
            .await;
        (status, body)
    }

    async fn code(&self) -> String {
        let (status, body) = self.owner("POST", "/v1/devices/pairing-code").await;
        assert_eq!(status, 201, "{body}");
        body["code"].as_str().unwrap().to_owned()
    }

    async fn pair(&self, code: &str, name: &str) -> (u16, Value) {
        let body = json!({ "code": code, "name": name, "platform": "iphone" });
        let (status, body, _) = self.send("POST", "/v1/devices/pair", &[], Some(body)).await;
        (status, body)
    }

    async fn paired(&self, name: &str) -> (String, String) {
        let (status, body) = self.pair(&self.code().await, name).await;
        assert_eq!(status, 201, "{body}");
        (
            body["token"].as_str().unwrap().to_owned(),
            body["device"]["id"].as_str().unwrap().to_owned(),
        )
    }
}

/// A code that isn't `code`.
fn wrong(code: &str) -> String {
    let first = if code.starts_with('0') { '1' } else { '0' };
    format!("{first}{}", &code[1..])
}

#[tokio::test]
async fn a_code_pairs_one_device_and_only_hashes_are_stored() {
    let world = world("devices-pair", Some(SECRET));
    let code = world.code().await;
    assert_eq!(code.len(), 11);
    let (status, body, headers) = world
        .send(
            "POST",
            "/v1/devices/pair",
            &[],
            Some(json!({ "code": code.to_lowercase(), "name": " Phone ", "platform": "iphone" })),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    assert_eq!(headers["cache-control"], "private, no-store");
    assert_eq!(body["device"]["name"], "Phone");
    assert_eq!(body["device"]["platform"], "iphone");
    assert_eq!(body["device"]["lastUsedAt"], Value::Null);
    let token = body["token"].as_str().unwrap().to_owned();
    assert_eq!(token.len(), 43, "256 bits as base64url");

    let (status, body) = world.pair(&code, "Second").await;
    assert_eq!(status, 403, "a code works once");
    assert_eq!(body["code"], PAIRING_CODE_INVALID);

    let (status, _) = world.device(&token, "GET", "/v1/goals").await;
    assert_eq!(status, 200);
    let (status, own) = world.device(&token, "GET", "/v1/devices/self").await;
    assert_eq!(status, 200);
    assert_eq!(own["name"], "Phone");
    assert!(own["lastUsedAt"].is_string());

    world.code().await;
    let stored = world
        .db
        .read(|tx, s| {
            let codes: Vec<SelectPairingCode> = tx.select(()).from(s.pairing_code).all()?;
            let devices: Vec<SelectDeviceToken> = tx.select(()).from(s.device_token).all()?;
            Ok((codes, devices))
        })
        .await
        .unwrap();
    assert_eq!((stored.0.len(), stored.1.len()), (1, 1));
    assert_eq!(stored.1[0].token_hash, sha256_hex(&token));
    let bytes = std::fs::read(&world.path).unwrap();
    let holds = |needle: &str| bytes.windows(needle.len()).any(|w| w == needle.as_bytes());
    assert!(holds("Phone") && !holds(&token) && !holds(&code) && !holds(&code.replace('-', "")));
}

#[tokio::test]
async fn revoking_refuses_the_next_request_and_leaves_other_devices() {
    let world = world("devices-revoke", Some(SECRET));
    let (phone, phone_id) = world.paired("Phone").await;
    let (watch, _) = world.paired("Watch").await;
    let (_, list) = world.owner("GET", "/v1/devices").await;
    assert_eq!(list["devices"].as_array().unwrap().len(), 2);
    assert_eq!(world.device(&phone, "GET", "/v1/goals").await.0, 200);

    let path = format!("/v1/devices/{phone_id}");
    assert_eq!(world.owner("DELETE", &path).await.0, 204);
    let (status, body) = world.device(&phone, "GET", "/v1/goals").await;
    assert_eq!((status, body["code"].as_str()), (401, Some(UNAUTHORIZED)));
    assert_eq!(world.owner("DELETE", &path).await.0, 404);
    assert_eq!(world.device(&watch, "GET", "/v1/goals").await.0, 200);

    assert_eq!(
        world.device(&watch, "DELETE", "/v1/devices/self").await.0,
        204
    );
    assert_eq!(world.device(&watch, "GET", "/v1/goals").await.0, 401);
    let (_, list) = world.owner("GET", "/v1/devices").await;
    assert_eq!(list["devices"], json!([]));
}

#[tokio::test]
async fn a_device_cannot_pair_or_manage_devices() {
    let world = world("devices-scope", Some(SECRET));
    let (phone, _) = world.paired("Phone").await;
    let (watch, watch_id) = world.paired("Watch").await;
    for (method, path) in [
        ("GET", "/v1/devices".to_owned()),
        ("POST", "/v1/devices/pairing-code".to_owned()),
        ("DELETE", "/v1/devices/pairing-code".to_owned()),
        ("DELETE", format!("/v1/devices/{watch_id}")),
    ] {
        let (status, body) = world.device(&phone, method, &path).await;
        assert_eq!(status, 403, "{method} {path}: {body}");
        assert_eq!(body["code"], "ownerOnly");
        // Adding the web's secret to a device's request doesn't promote it.
        let bearer = format!("Bearer {phone}");
        let both = [
            ("authorization", bearer.as_str()),
            (INTERNAL_TOKEN_HEADER, SECRET),
        ];
        assert_eq!(world.send(method, &path, &both, None).await.0, 403);
    }
    assert_eq!(world.device(&watch, "GET", "/v1/goals").await.0, 200);
}

#[tokio::test]
async fn five_wrong_codes_lock_the_open_one() {
    let world = world("devices-attempts", Some(SECRET));
    let code = world.code().await;
    // Text that can't be a code isn't a guess.
    assert_eq!(world.pair("hello", "Phone").await.0, 403);
    for left in (0..MAX_ATTEMPTS).rev() {
        assert_eq!(world.pair(&wrong(&code), "Phone").await.0, 403);
        let (_, list) = world.owner("GET", "/v1/devices").await;
        if left == 0 {
            assert_eq!(list["pairing"], Value::Null);
        } else {
            assert_eq!(list["pairing"]["attemptsLeft"], left);
        }
    }
    assert_eq!(world.pair(&code, "Phone").await.0, 403, "locked");
    let next = world.code().await;
    assert_eq!(world.pair(&next, "Phone").await.0, 201);
}

#[tokio::test]
async fn expired_replaced_and_cancelled_codes_are_refused() {
    let world = world("devices-expiry", Some(SECRET));
    let first = world.code().await;
    let second = world.code().await;
    assert_eq!(world.pair(&first, "Phone").await.0, 403, "replaced");
    world
        .db
        .write(|tx, s| {
            tx.update(s.pairing_code)
                .set(
                    UpdatePairingCode::default().with_expires_at(time_text(
                        Timestamp::now() - SignedDuration::from_secs(1),
                    )),
                )
                .r#where(eq(s.pairing_code.id, 1))
                .execute()
        })
        .await
        .unwrap();
    assert_eq!(world.pair(&second, "Phone").await.0, 403, "expired");
    let third = world.code().await;
    assert_eq!(
        world.owner("DELETE", "/v1/devices/pairing-code").await.0,
        204
    );
    assert_eq!(world.pair(&third, "Phone").await.0, 403, "cancelled");
}

#[tokio::test]
async fn two_devices_racing_for_one_code_get_one_token() {
    let world = world("devices-race", Some(SECRET));
    let code = world.code().await;
    let (a, b) = tokio::join!(world.pair(&code, "A"), world.pair(&code, "B"));
    let mut statuses = [a.0, b.0];
    statuses.sort_unstable();
    assert_eq!(statuses, [201, 403]);
}

#[tokio::test]
async fn with_the_shared_secret_every_other_caller_is_refused() {
    let world = world("devices-secret", Some(SECRET));
    assert_eq!(world.owner("GET", "/v1/goals").await.0, 200);
    let refused: [&[(&str, &str)]; 6] = [
        &[],
        &[("host", "127.0.0.1:4330")],
        &[(INTERNAL_TOKEN_HEADER, "guess")],
        &[(INTERNAL_TOKEN_HEADER, "")],
        &[("authorization", "Bearer guess")],
        // A bad bearer token isn't rescued by the secret.
        &[
            ("authorization", "Bearer guess"),
            (INTERNAL_TOKEN_HEADER, SECRET),
        ],
    ];
    for headers in refused {
        let (status, body, answer) = world.send("GET", "/v1/goals", headers, None).await;
        assert_eq!(status, 401, "{headers:?}");
        assert_eq!(body["code"], UNAUTHORIZED);
        assert_eq!(answer["www-authenticate"], "Bearer");
    }
    // Unknown paths don't reveal themselves either.
    assert_eq!(world.send("GET", "/v1/nope", &[], None).await.0, 401);
}

#[tokio::test]
async fn without_the_shared_secret_only_this_machine_gets_in_and_pairing_is_off() {
    let world = world("devices-local", None);
    let local = [("host", "127.0.0.1:4330")];
    assert_eq!(world.send("GET", "/v1/goals", &local, None).await.0, 200);
    // The web may already send its secret before the server is given it.
    let with_secret = [local[0], (INTERNAL_TOKEN_HEADER, SECRET)];
    assert_eq!(
        world.send("GET", "/v1/goals", &with_secret, None).await.0,
        200
    );
    for remote in [
        vec![("host", "coach.tail1234.ts.net")],
        vec![local[0], ("x-forwarded-for", "100.64.0.9")],
        vec![local[0], ("tailscale-user-login", "someone")],
        // A page in a browser on this machine.
        vec![local[0], ("origin", "https://evil.example")],
        vec![local[0], ("sec-fetch-site", "cross-site")],
    ] {
        assert_eq!(world.send("GET", "/v1/goals", &remote, None).await.0, 401);
    }
    let (status, body, _) = world
        .send("POST", "/v1/devices/pairing-code", &local, None)
        .await;
    assert_eq!(status, 409);
    assert_eq!(body["code"], "internalTokenRequired");
    let (_, list, _) = world.send("GET", "/v1/devices", &local, None).await;
    assert_eq!(list["canPair"], false);
    assert_eq!(world.pair("01AB1-C0DEF", "Phone").await.0, 403);
}

#[tokio::test]
async fn bad_pairing_bodies_are_not_quoted_back() {
    let world = world("devices-body", Some(SECRET));
    let code = world.code().await;
    for body in [
        json!({ "code": code, "name": "Phone", "platform": "toaster-PRIVATE" }),
        json!({ "code": code, "name": "  ", "platform": "iphone" }),
        json!({ "code": code, "name": "PRIVATE".repeat(20), "platform": "iphone" }),
        json!({ "code": code }),
    ] {
        let (status, answer, _) = world
            .send("POST", "/v1/devices/pair", &[], Some(body))
            .await;
        assert_eq!(status, 422);
        let answer = answer.to_string();
        assert!(!answer.contains("PRIVATE") && !answer.contains(&code));
    }
    assert_eq!(
        world.pair(&code, "Phone").await.0,
        201,
        "the code is unspent"
    );
}
