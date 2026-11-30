use std::io::Write;

use axum::body::{Body, to_bytes};
use axum::http::Request as HttpRequest;
use flate2::Compression;
use flate2::write::GzEncoder;
use tower::ServiceExt;

use super::super::tests::build;
use super::*;

const INSTALL: &str = "123e4567-e89b-42d3-a456-426614174000";

async fn send(
    app: &axum::Router,
    method: &str,
    uri: &str,
    ip: &str,
    gzip: bool,
    body: Vec<u8>,
) -> Response {
    let mut request = HttpRequest::builder()
        .method(method)
        .uri(uri)
        .header("x-forwarded-for", ip)
        .header("content-type", "application/json");
    let body = if gzip {
        request = request.header("content-encoding", "gzip");
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&body).unwrap();
        gz.finish().unwrap()
    } else {
        body
    };
    app.clone()
        .oneshot(request.body(Body::from(body)).unwrap())
        .await
        .unwrap()
}

async fn body_text(response: Response) -> String {
    String::from_utf8(
        to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap()
}

async fn some_item() -> i64 {
    *super::super::reference::named_items()
        .await
        .unwrap()
        .iter()
        .next()
        .unwrap()
}

fn upload(install: &str, item: i64) -> Vec<u8> {
    json!({
        "install": install,
        "npcs": [{"npc_id": 1, "kills": 30, "skins": 0}],
        "items": [
            {"npc_id": 1, "kind": "loot", "item_id": item, "drops": 3, "quantity": 4},
            {"npc_id": 1, "kind": "loot", "item_id": -5, "drops": 3, "quantity": 4},
        ],
    })
    .to_string()
    .into_bytes()
}

#[tokio::test]
async fn an_upload_shows_up_in_the_observed_csv_and_can_be_deleted() {
    let (app, loot) = build(5, 5).await;
    let item = some_item().await;
    let ip = "203.0.113.7";
    let response = send(&app, "POST", "/v1/loot", ip, false, upload(INSTALL, item)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body_text(response).await,
        r#"{"dropped":1,"items":1,"npcs":1}"#
    );
    loot.refresh().await.unwrap();
    let response = send(&app, "GET", "/v1/loot/observed", ip, false, vec![]).await;
    assert!(response.headers().contains_key("x-scout-updated"));
    let csv = body_text(response).await;
    assert!(csv.starts_with("npc_id,kind,item_id,drops,quantity,kills,skins,contributors\n"));
    assert!(csv.contains(&format!("1,loot,{item},3,4,30,0,1\n")));

    let uri = format!("/v1/loot/{INSTALL}");
    let response = send(&app, "DELETE", &uri, ip, false, vec![]).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    loot.refresh().await.unwrap();
    let response = send(&app, "GET", "/v1/loot/observed", ip, false, vec![]).await;
    assert_eq!(body_text(response).await.lines().count(), 1);
}

#[tokio::test]
async fn bad_ids_and_bodies_are_refused() {
    let (app, _) = build(5, 5).await;
    let ip = "203.0.113.7";
    let bad = upload("not-a-uuid", 1);
    let response = send(&app, "POST", "/v1/loot", ip, false, bad).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = send(&app, "POST", "/v1/loot", ip, false, b"{".to_vec()).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = send(&app, "DELETE", "/v1/loot/nope", ip, false, vec![]).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn gzip_bodies_are_accepted_and_the_size_is_limited() {
    let (app, _) = build(5, 5).await;
    let item = some_item().await;
    let ip = "203.0.113.7";
    let response = send(&app, "POST", "/v1/loot", ip, true, upload(INSTALL, item)).await;
    assert_eq!(response.status(), StatusCode::OK);
    // Over 8 MB once decompressed, tiny once compressed.
    let mut big = upload(INSTALL, item);
    big.extend(std::iter::repeat_n(b' ', crate::loot::MAX_BODY));
    let response = send(&app, "POST", "/v1/loot", ip, true, big).await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn too_many_lines_are_refused() {
    let (app, _) = build(5, 5).await;
    let npcs: Vec<_> = (1..=20_001)
        .map(|i| json!({"npc_id": i, "kills": 1, "skins": 0}))
        .collect();
    let body = json!({"install": INSTALL, "npcs": npcs, "items": []});
    let response = send(
        &app,
        "POST",
        "/v1/loot",
        "203.0.113.7",
        false,
        body.to_string().into_bytes(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn the_fourth_quick_upload_of_an_address_is_limited() {
    let (app, _) = build(50, 50).await;
    let item = some_item().await;
    for _ in 0..3 {
        let response = send(
            &app,
            "POST",
            "/v1/loot",
            "203.0.113.8",
            false,
            upload(INSTALL, item),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
    }
    let response = send(
        &app,
        "POST",
        "/v1/loot",
        "203.0.113.8",
        false,
        upload(INSTALL, item),
    )
    .await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    // Another address, and a trusted one, are not affected.
    let response = send(
        &app,
        "POST",
        "/v1/loot",
        "203.0.113.9",
        false,
        upload(INSTALL, item),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let response = send(
        &app,
        "POST",
        "/v1/loot",
        "192.0.2.9",
        false,
        upload(INSTALL, item),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
}
