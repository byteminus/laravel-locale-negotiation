use http::header::{ACCEPT_LANGUAGE, CONTENT_LANGUAGE, HeaderMap, HeaderValue, VARY};
use http::{Request, Response};
use laravel::axum::body::{Body, to_bytes};
use laravel::axum::routing::get;
use laravel::axum::{Extension, Router};
use laravel_locale_negotiation::{ConfigError, Locale, LocaleLayer};
use tower::ServiceExt;

fn locale_for(preferences: &[&'static str]) -> String {
    let layer = LocaleLayer::new(["en", "bn", "fr-CA"], "en").unwrap();
    let mut headers = HeaderMap::new();
    for &value in preferences {
        headers.append(ACCEPT_LANGUAGE, HeaderValue::from_static(value));
    }
    layer.negotiate(&headers).to_string()
}

#[test]
fn negotiates_quality_across_multiple_fields_and_preserves_configured_case() {
    assert_eq!(locale_for(&["bn;q=0.7", "FR-ca;q=0.8"]), "fr-CA");
    assert_eq!(locale_for(&["fr, bn;q=0.8"]), "fr-CA");
}

#[test]
fn exact_exclusion_overrides_a_broader_range() {
    assert_eq!(locale_for(&["fr;q=1, fr-CA;q=0, bn;q=0.5"]), "bn");
    assert_eq!(locale_for(&["en;q=0, *;q=0.6"]), "bn");
}

#[test]
fn uses_default_for_missing_unknown_or_invalid_preferences() {
    for preferences in [vec![], vec!["de"], vec!["bn;q=1.1"], vec!["*;q=0"]] {
        assert_eq!(locale_for(&preferences), "en");
    }
    assert_eq!(locale_for(&["bn;q=0.0001, fr-ca;q=0.2"]), "fr-CA");
    assert_eq!(locale_for(&["bn;q=0.2, fr-ca;q=0.200"]), "fr-CA");
}

#[test]
fn ignores_preferences_beyond_the_header_budget() {
    let layer = LocaleLayer::new(["en", "bn"], "en").unwrap();
    let headers = HeaderMap::from_iter([(
        ACCEPT_LANGUAGE,
        HeaderValue::from_bytes("bn,".repeat(3_000).as_bytes()).unwrap(),
    )]);
    assert_eq!(layer.negotiate(&headers).as_str(), "en");
}

#[test]
fn rejects_invalid_duplicate_or_missing_locales() {
    assert_eq!(
        LocaleLayer::new(["en", "bn_BD"], "en").unwrap_err(),
        ConfigError::InvalidTag("bn_BD".to_owned())
    );
    assert_eq!(
        LocaleLayer::new(["en", "EN"], "en").unwrap_err(),
        ConfigError::DuplicateTag("EN".to_owned())
    );
    assert_eq!(
        LocaleLayer::new(["en"], "bn").unwrap_err(),
        ConfigError::UnsupportedDefault("bn".to_owned())
    );
}

#[tokio::test]
async fn extends_laravel_axum_requests_and_preserves_response_vary() {
    let app = Router::new()
        .route(
            "/",
            get(|Extension(locale): Extension<Locale>| async move {
                Response::builder()
                    .header(VARY, "Accept-Encoding")
                    .body(Body::from(locale.to_string()))
                    .unwrap()
            }),
        )
        .layer(LocaleLayer::new(["en", "bn"], "en").unwrap());

    let response = app
        .oneshot(
            Request::builder()
                .header(ACCEPT_LANGUAGE, "bn")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.headers()[CONTENT_LANGUAGE], "bn");
    assert_eq!(
        response.headers().get_all(VARY).iter().collect::<Vec<_>>(),
        ["Accept-Encoding", "Accept-Language"]
    );
    assert_eq!(
        to_bytes(response.into_body(), 8).await.unwrap().as_ref(),
        b"bn"
    );
}

#[tokio::test]
async fn preserves_language_override_and_existing_vary_rules() {
    for vary in ["*", "accept-language, Accept-Encoding"] {
        let app = Router::new()
            .route(
                "/",
                get(move || async move {
                    Response::builder()
                        .header(VARY, vary)
                        .header(CONTENT_LANGUAGE, "fr")
                        .body(Body::empty())
                        .unwrap()
                }),
            )
            .layer(LocaleLayer::new(["en", "bn"], "en").unwrap());
        let response = app.oneshot(Request::new(Body::empty())).await.unwrap();
        assert_eq!(response.headers()[CONTENT_LANGUAGE], "fr");
        assert_eq!(
            response.headers().get_all(VARY).iter().collect::<Vec<_>>(),
            [vary]
        );
    }
}
