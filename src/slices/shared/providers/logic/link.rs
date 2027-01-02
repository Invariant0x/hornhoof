//! Only the official pages of the providers are shown as sign-in links.
use reqwest::Url;

const CODEX: &str = "https://auth.openai.com/codex/device";
/// Claude's authorize page with the opaque challenge of its CLI: 44 characters from `setup-token`, 45 from `auth login`.
const CLAUDE: &str = "https://claude.ai/oauth/authorize?";

fn device_code(code: &str) -> bool {
    (4..=16).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The page of `raw` when it is a plain https page: no user, port, fragment or anything a browser reads otherwise.
fn page(raw: &str) -> Option<Url> {
    if raw.len() > 8192 || raw.contains('\\') || raw.chars().any(char::is_whitespace) {
        return None;
    }
    let authority = raw.strip_prefix("https://")?.split(['/', '?', '#']).next()?;
    let url = Url::parse(raw).ok()?;
    (!authority.contains(['@', ':']) && url.fragment().is_none()).then_some(url)
}

fn kimi(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    ["kimi.com", "kimi.ai"].iter().any(|&domain| {
        let under = |sub: &str| sub.len() > 1 && sub.ends_with('.');
        host == domain || host.strip_suffix(domain).is_some_and(under)
    })
}

fn google(url: &Url) -> bool {
    url.host_str() == Some("accounts.google.com")
        && matches!(url.path(), "/o/oauth2/auth" | "/o/oauth2/v2/auth")
        && url.query().is_some()
}

fn xai(url: &Url) -> bool {
    url.host_str() == Some("accounts.x.ai") && url.path() == "/oauth2/device"
}

/// Whether the link of `program`, with the code a person enters there, is the form its provider uses.
pub(super) fn official(program: &str, url: &str, code: Option<&str>) -> bool {
    match (program, code) {
        ("codex", Some(code)) => url == CODEX && device_code(code),
        ("kimi", Some(code)) => page(url).is_some_and(|url| kimi(&url)) && device_code(code),
        ("grok", Some(code)) => page(url).is_some_and(|url| xai(&url)) && device_code(code),
        ("antigravity", None) => page(url).is_some_and(|url| google(&url)),
        ("claude", None) => url.strip_prefix(CLAUDE).is_some_and(|opaque| {
            let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_".contains(&b);
            matches!(opaque.len(), 44 | 45) && opaque.bytes().all(plain)
        }),
        _ => false,
    }
}

#[cfg(test)]
#[path = "../tests/link_tests.rs"]
mod tests;
