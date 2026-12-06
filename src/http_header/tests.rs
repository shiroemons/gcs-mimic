use super::*;
use std::assert_matches;

#[test]
fn utf8_value_keeps_non_ascii_text_and_refuses_control_characters() {
    let disposition = "attachment; filename=\"é.csv\"";
    assert_eq!(
        utf8_value(disposition).unwrap().as_bytes(),
        disposition.as_bytes()
    );
    assert_eq!(utf8_value("a\tb").unwrap().as_bytes(), b"a\tb");
    for refused in ["a\nb", "a\rb", "a\0b", "a\u{7f}b"] {
        assert!(utf8_value(refused).is_err(), "{refused:?}");
    }
}

#[test]
fn sole_distinguishes_absent_opaque_and_repeated_fields() {
    let mut headers = HeaderMap::new();
    assert!(sole(&headers, "x-value").value().unwrap().is_none());
    let opaque = HeaderValue::from_bytes(&[0xff]).unwrap();
    headers.append("x-value", opaque.clone());
    assert_eq!(sole(&headers, "x-value").value().unwrap(), Some(&opaque));
    assert_matches!(sole(&headers, "x-value").text(), Err(TextError::Invalid(_)));
    headers.append("x-value", HeaderValue::from_static("ok"));
    assert!(sole(&headers, "x-value").value().is_err());
}

#[test]
fn text_reports_repetition_before_a_non_text_first_value_and_keeps_spelling() {
    let mut headers = HeaderMap::new();
    headers.append("x-value", HeaderValue::from_bytes(&[0xff]).unwrap());
    headers.append("x-value", HeaderValue::from_static("ok"));
    assert_matches!(
        sole(&headers, "x-value").text(),
        Err(TextError::Repeated(_))
    );
    headers.insert("x-value", HeaderValue::from_static(" a b "));
    assert_eq!(sole(&headers, "x-value").text().unwrap(), Some(" a b "));
}
