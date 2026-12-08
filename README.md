# Laravel Locale Negotiation

Choose a supported response language from the request's `Accept-Language` header. The Tower middleware works with Laravel Rust 0.2 and exposes the chosen locale as a request extension.

## Install

```toml
[dependencies]
laravel-locale-negotiation = { git = "https://github.com/byteminus/laravel-locale-negotiation", tag = "v1.0.0" }
```

Add the middleware to your Laravel Rust application builder and extract the locale in your handlers.

```rust
use laravel::Application;
use laravel::axum::Extension;
use laravel::http::layer;
use laravel_locale_negotiation::{Locale, LocaleLayer};

async fn welcome(Extension(locale): Extension<Locale>) -> &'static str {
    match locale.as_str() {
        "bn" => "স্বাগতম",
        "fr-CA" => "Bienvenue",
        _ => "Welcome",
    }
}

let locales = LocaleLayer::new(["en", "bn", "fr-CA"], "en")?;

let app = Application::configure()
    .with_routing(|routing, _| {
        routing.web(|routes| {
            routes.get("/", welcome);
        });
    })
    .with_middleware(move |middleware, _| {
        middleware.append(layer(locales.clone()));
    });
```

The complete application wiring is in [examples/laravel.rs](examples/laravel.rs). In an existing Laravel Rust application, register the middleware through your application builder and launch it as usual.

```sh
curl -i -H 'Accept-Language: bn, en;q=0.5' http://127.0.0.1:8000/
```

The handler determines what it renders using the selected locale. For routes without localized representations, scope the layer to routes that need it.

## Matching rules

- The supported list is an allowlist and contains the default locale. Configured tags are preserved as written and matched case-insensitively. Duplicate tags and invalid tag syntax are rejected.
- The most specific matching language range establishes a locale's weight. A broad request such as `fr` can match `fr-CA`. Include a separate `fr` preference if requests for a different French region should fall back to generic French.
- The highest positive quality wins. Equal weights prefer specificity, request order, then configured locale order with the default first. An explicit `q=0` prevents broader positive ranges from selecting that locale.
- Missing, nonmatching, or oversized preferences use the default. Malformed preference entries are ignored. If a client excludes every available locale, the middleware also uses the default.
- Responses get `Content-Language` and `Vary: Accept-Language`. A handler-supplied `Content-Language` is preserved, as are existing `Vary` fields.

## Develop

```sh
cargo fmt --check
cargo test --all-targets
```

MIT licensed. This is an independent ByteMinus package for Laravel Rust.
