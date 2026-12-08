use std::process::ExitCode;

use laravel::Application;
use laravel::axum::Extension;
use laravel::http::layer;
use laravel::routing::Router;
use laravel_locale_negotiation::{Locale, LocaleLayer};

async fn home(Extension(locale): Extension<Locale>) -> &'static str {
    match locale.as_str() {
        "bn" => "স্বাগতম",
        "fr-CA" => "Bienvenue",
        _ => "Welcome",
    }
}

fn web(router: &mut Router) {
    router.get("/", home);
}

fn main() -> ExitCode {
    let locales = LocaleLayer::new(["en", "bn", "fr-CA"], "en")
        .expect("supported locale configuration is valid");

    Application::configure()
        .with_routing(|routing, _| {
            routing.web(web);
        })
        .with_middleware(move |middleware, _| {
            middleware.append(layer(locales.clone()));
        })
        .run()
}
