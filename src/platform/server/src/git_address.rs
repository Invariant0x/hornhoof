//! Where a repository of the project may be: one rule for the naming of a repository and for the copies of its
//! tasks, so an address that was taken is never refused later.

/// `https`, or plain `http` to this very computer; no name or password in the link.
pub fn parse(url: &str) -> Option<reqwest::Url> {
    // Git gets the words as they are and knows neither `HTTP://` nor `http:host`.
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return None;
    }
    // A parser drops or rewrites these, and git would get the words as they are.
    if url
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    let parsed = reqwest::Url::parse(url).ok()?;
    let local = matches!(parsed.host_str(), Some("127.0.0.1" | "localhost"));
    let fits = (parsed.scheme() == "https" || parsed.scheme() == "http" && local)
        && parsed.host_str().is_some()
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.query().is_none()
        && parsed.fragment().is_none()
        // Either breaks the settings every git of the line is given, not only this repository's.
        && !parsed.as_str().contains(['\'', '=']);
    fits.then_some(parsed)
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn https_anywhere_and_plain_http_only_on_this_computer() {
        for good in [
            "https://github.com/acme/shop.git",
            "http://127.0.0.1:8446/shop.git",
            "http://localhost/shop",
        ] {
            assert!(parse(good).is_some(), "{good}");
        }
        for bad in [
            "http://example.test/shop.git",
            "http://127.0.0.1.example.test/shop.git",
            "https://name:word@example.test/shop.git",
            "https://example.test/shop.git?x",
            "https://example.test/a shop.git",
            "https://example.test/shop\n.git",
            "ssh://example.test/shop.git",
            "HTTP://localhost/shop.git",
            "http:localhost/shop.git",
            "ext::sh -c true",
            "/srv/shop.git",
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }
}
