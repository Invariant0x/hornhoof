//! Where a browser request came from, read from its headers: one rule for the session gate and
//! every slice. Statuses and texts are the caller's (the platform adds no text of its own).
use axum::http::{HeaderMap, header};

/// The browser says the request came from another site: Sec-Fetch-Site is there and is neither
/// `same-origin` nor `none` (an address typed or opened by the user).
pub fn cross_site(headers: &HeaderMap) -> bool {
    headers
        .get("sec-fetch-site")
        .is_some_and(|v| v != "same-origin" && v != "none")
}

/// Why the request's Origin cannot be taken as one origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadOrigin {
    /// More than one Origin header.
    Several,
    /// An Origin that is not visible ASCII text.
    Unreadable,
}

/// The request's one readable Origin, or none when it has no Origin.
pub fn single(headers: &HeaderMap) -> Result<Option<&str>, BadOrigin> {
    if headers.get_all(header::ORIGIN).iter().count() > 1 {
        return Err(BadOrigin::Several);
    }
    headers
        .get(header::ORIGIN)
        .map(|v| v.to_str().map_err(|_| BadOrigin::Unreadable))
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(pairs: &[(&'static str, HeaderValue)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(*name, value.clone());
        }
        map
    }

    /// A3-R4: only a Sec-Fetch-Site other than same-origin and none is cross-site; no header is
    /// not.
    #[test]
    fn cross_site_is_any_sec_fetch_site_but_same_origin_and_none() {
        assert!(!cross_site(&HeaderMap::new()));
        for allowed in ["same-origin", "none"] {
            let h = headers(&[("sec-fetch-site", HeaderValue::from_static(allowed))]);
            assert!(!cross_site(&h), "{allowed}");
        }
        for refused in ["same-site", "cross-site", ""] {
            let h = headers(&[("sec-fetch-site", HeaderValue::from_static(refused))]);
            assert!(cross_site(&h), "{refused}");
        }
    }

    /// A3-R4: no Origin and one readable Origin pass; several and an unreadable one are refused
    /// with their reason.
    #[test]
    fn single_origin_is_one_readable_origin_or_none() {
        let local = HeaderValue::from_static("http://127.0.0.1:3000");
        assert_eq!(single(&HeaderMap::new()), Ok(None));
        let one = headers(&[("origin", local.clone())]);
        assert_eq!(single(&one), Ok(Some("http://127.0.0.1:3000")));
        let two = headers(&[("origin", local.clone()), ("origin", local)]);
        assert_eq!(single(&two), Err(BadOrigin::Several));
        let bytes = HeaderValue::from_bytes(b"http://\xff").expect("opaque header bytes");
        assert_eq!(
            single(&headers(&[("origin", bytes)])),
            Err(BadOrigin::Unreadable)
        );
    }
}
