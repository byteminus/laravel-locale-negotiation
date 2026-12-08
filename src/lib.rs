//! Select a supported language for each Laravel Rust or Tower request.
#![forbid(unsafe_code)]

use http::header::{ACCEPT_LANGUAGE, CONTENT_LANGUAGE, HeaderMap, HeaderValue, VARY};
use http::{Request, Response};
use std::cmp::Reverse;
use std::collections::HashSet;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tower_layer::Layer;
use tower_service::Service;

const MAX_HEADER_BYTES: usize = 8_192;

/// The locale chosen for the request, available in its extensions.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Locale(Arc<str>);

impl Locale {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A supported locale could not be registered.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConfigError {
    InvalidTag(String),
    DuplicateTag(String),
    UnsupportedDefault(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTag(tag) => write!(f, "invalid locale tag {tag:?}"),
            Self::DuplicateTag(tag) => write!(f, "duplicate locale tag {tag:?}"),
            Self::UnsupportedDefault(tag) => write!(f, "default locale {tag:?} is not supported"),
        }
    }
}

impl std::error::Error for ConfigError {}

#[derive(Debug)]
struct SupportedLocale {
    locale: Locale,
    normalized: String,
    header: HeaderValue,
}

/// Selects a configured locale and adds it to each request's extensions.
#[derive(Clone, Debug)]
pub struct LocaleLayer {
    // The default is first, followed by the remaining locales in configured order.
    supported: Arc<[SupportedLocale]>,
}

impl LocaleLayer {
    /// Configure the allowed locales and a default from the same list.
    pub fn new<I, T>(supported: I, default: &str) -> Result<Self, ConfigError>
    where
        I: IntoIterator<Item = T>,
        T: AsRef<str>,
    {
        let mut seen = HashSet::new();
        let mut locales = Vec::new();
        for tag in supported {
            let tag = tag.as_ref();
            if !valid_tag(tag) {
                return Err(ConfigError::InvalidTag(tag.to_owned()));
            }
            let normalized = tag.to_ascii_lowercase();
            if !seen.insert(normalized.clone()) {
                return Err(ConfigError::DuplicateTag(tag.to_owned()));
            }
            let header =
                HeaderValue::from_str(tag).map_err(|_| ConfigError::InvalidTag(tag.to_owned()))?;
            locales.push(SupportedLocale {
                locale: Locale(Arc::from(tag)),
                normalized,
                header,
            });
        }
        let default_index = locales
            .iter()
            .position(|locale| locale.normalized.eq_ignore_ascii_case(default))
            .ok_or_else(|| ConfigError::UnsupportedDefault(default.to_owned()))?;
        let default_locale = locales.remove(default_index);
        locales.insert(0, default_locale);
        Ok(Self {
            supported: locales.into(),
        })
    }

    /// Select a matching locale, or return the configured default.
    pub fn negotiate(&self, headers: &HeaderMap) -> Locale {
        self.selected(headers).locale.clone()
    }

    fn selected(&self, headers: &HeaderMap) -> &SupportedLocale {
        let mut preferences = Vec::new();
        let mut total_bytes = 0;
        for value in headers.get_all(ACCEPT_LANGUAGE) {
            total_bytes += value.as_bytes().len() + 1;
            if total_bytes > MAX_HEADER_BYTES {
                return &self.supported[0];
            }
            if let Ok(value) = value.to_str() {
                preferences.extend(value.split(',').filter_map(Preference::parse));
            }
        }

        let mut best = None;
        for (locale_index, locale) in self.supported.iter().enumerate() {
            let preference = preferences
                .iter()
                .enumerate()
                .filter_map(|(position, preference)| {
                    preference
                        .specificity(&locale.normalized)
                        .map(|specificity| (specificity, Reverse(position), preference.quality))
                })
                // A more specific range sets the weight, including q=0.
                .max_by_key(|&(specificity, position, _)| (specificity, position));
            if let Some((specificity, position, quality)) = preference {
                let rank = (quality, specificity, position, Reverse(locale_index));
                if quality > 0 && best.is_none_or(|(previous, _)| rank > previous) {
                    best = Some((rank, locale));
                }
            }
        }

        best.map_or(&self.supported[0], |(_, locale)| locale)
    }
}

fn valid_tag(tag: &str) -> bool {
    let mut subtags = tag.split('-');
    let Some(primary) = subtags.next() else {
        return false;
    };
    (1..=8).contains(&primary.len())
        && primary.bytes().all(|byte| byte.is_ascii_alphabetic())
        && subtags.all(|subtag| {
            (1..=8).contains(&subtag.len())
                && subtag.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
}

struct Preference {
    range: String,
    quality: u16,
}

impl Preference {
    fn parse(member: &str) -> Option<Self> {
        let (range, weight) = match member.split_once(';') {
            Some((range, weight)) => (range, Some(weight.trim())),
            None => (member, None),
        };
        let range = range.trim();
        if range != "*" && !valid_tag(range) {
            return None;
        }
        let quality = match weight {
            None => 1_000,
            Some(weight) => {
                let (name, value) = weight.split_once('=')?;
                if !name.trim().eq_ignore_ascii_case("q") {
                    return None;
                }
                parse_quality(value.trim())?
            }
        };
        Some(Self {
            range: range.to_ascii_lowercase(),
            quality,
        })
    }

    fn specificity(&self, tag: &str) -> Option<(usize, bool)> {
        if self.range == "*" {
            return Some((0, false));
        }
        if tag == self.range {
            return Some((self.range.len(), true));
        }
        tag.strip_prefix(&self.range)
            .filter(|rest| rest.starts_with('-'))
            .map(|_| (self.range.len(), false))
    }
}

fn parse_quality(value: &str) -> Option<u16> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if fraction.len() > 3 || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let scale = 10_u16.pow(3 - fraction.len() as u32);
    let fractional = fraction.parse::<u16>().unwrap_or(0) * scale;
    match whole {
        "0" => Some(fractional),
        "1" if fractional == 0 => Some(1_000),
        _ => None,
    }
}

impl<S> Layer<S> for LocaleLayer {
    type Service = LocaleService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        LocaleService {
            inner,
            locales: self.clone(),
        }
    }
}

/// The service produced by applying a LocaleLayer.
#[derive(Clone, Debug)]
pub struct LocaleService<S> {
    inner: S,
    locales: LocaleLayer,
}

impl<S, ReqBody, ResBody> Service<Request<ReqBody>> for LocaleService<S>
where
    S: Service<Request<ReqBody>, Response = Response<ResBody>>,
    S::Future: Send + 'static,
{
    type Response = Response<ResBody>;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, mut request: Request<ReqBody>) -> Self::Future {
        let selected = self.locales.selected(request.headers());
        request.extensions_mut().insert(selected.locale.clone());
        let content_language = selected.header.clone();
        let response = self.inner.call(request);
        Box::pin(async move {
            let mut response = response.await?;
            let headers = response.headers_mut();
            headers.entry(CONTENT_LANGUAGE).or_insert(content_language);
            if !has_language_vary(headers) {
                headers.append(VARY, HeaderValue::from_static("Accept-Language"));
            }
            Ok(response)
        })
    }
}

fn has_language_vary(headers: &HeaderMap) -> bool {
    headers
        .get_all(VARY)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|name| name == "*" || name.eq_ignore_ascii_case("accept-language"))
}
