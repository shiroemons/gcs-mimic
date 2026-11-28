use super::*;
use hyper::header::HeaderValue;
use std::assert_matches;

#[test]
fn tokens_require_one_visible_text_value() {
    let mut headers = HeaderMap::new();
    assert!(IdempotencyToken::from_headers(&headers).unwrap().is_none());
    headers.insert(
        IdempotencyToken::HEADER,
        HeaderValue::from_bytes(&[0xff]).unwrap(),
    );
    assert_matches!(
        IdempotencyToken::from_headers(&headers).map(drop),
        Err(TokenError::Header(TextError::Invalid(_)))
    );
    headers.append(
        IdempotencyToken::HEADER,
        HeaderValue::from_static("repeated"),
    );
    assert_matches!(
        IdempotencyToken::from_headers(&headers).map(drop),
        Err(TokenError::Header(TextError::Repeated(_)))
    );
}

#[test]
fn tokens_refuse_empty_values_and_keep_nonempty_spelling() {
    let mut headers = HeaderMap::new();
    for empty in ["", " ", " \t"] {
        headers.insert(IdempotencyToken::HEADER, HeaderValue::from_static(empty));
        assert_matches!(
            IdempotencyToken::from_headers(&headers).map(drop),
            Err(TokenError::Empty)
        );
    }
    headers.insert(
        IdempotencyToken::HEADER,
        HeaderValue::from_static(" opaque, token=1 "),
    );
    let token = IdempotencyToken::from_headers(&headers).unwrap().unwrap();
    assert_eq!(token.as_str(), " opaque, token=1 ");
}
