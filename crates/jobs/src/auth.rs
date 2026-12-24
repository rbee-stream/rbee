use axum::http::{header::AUTHORIZATION, HeaderMap};
use std::hint::black_box;

/// The token of an `Authorization: Bearer` header
pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    let (scheme, token) = headers.get(AUTHORIZATION)?.to_str().ok()?.split_once(' ')?;
    Some(token.trim()).filter(|token| scheme.eq_ignore_ascii_case("bearer") && !token.is_empty())
}

/// Whether two secrets are equal. The time it takes tells only their length.
pub fn same_secret(a: &str, b: &str) -> bool {
    let differs = |(x, y)| x ^ y;
    let difference = a.bytes().zip(b.bytes()).map(differs).fold(0, |all, bits| black_box(all | bits));
    a.len() == b.len() && difference == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_bearer_header_has_a_token() {
        for (header, token) in [
            ("Bearer t", Some("t")),
            ("bearer  t ", Some("t")),
            ("Basic t", None),
            ("Bearer", None),
            ("Bearer ", None),
            ("t", None),
        ] {
            let headers = HeaderMap::from_iter([(AUTHORIZATION, header.parse().unwrap())]);
            assert_eq!(bearer(&headers), token, "{header:?}");
        }
        assert_eq!(bearer(&HeaderMap::new()), None);
    }

    #[test]
    fn secrets_are_equal_only_as_a_whole() {
        assert!(same_secret("secret", "secret"));
        for other in ["", "secre", "secret1", "Secret", "secreT"] {
            assert!(!same_secret("secret", other) && !same_secret(other, "secret"), "{other}");
        }
    }
}
