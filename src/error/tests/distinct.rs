//! The check behind [`Report`](crate::error::Report) in tests: no error may repeat the text of
//! its source. The consumers' error types appear here, not in the foundation module, so the
//! module stays free of knowledge of the layers above it.

use std::error::Error;

pub(crate) fn assert_distinct_causes(error: &(dyn Error + 'static)) {
    let mut outer = error;
    while let Some(inner) = outer.source() {
        assert!(
            !outer.to_string().ends_with(&inner.to_string())
                || upstream_repeat(outer, inner)
                || crate::fsutil::clone_failure_pair(outer, inner)
                || retained_diagnostic_pair(outer, inner)
                || crate::storage::failure::tests::public_source::compatible_pair(outer, inner),
            "error repeats its source: {outer:?} -> {inner:?}"
        );
        outer = inner;
    }
}

fn retained_diagnostic_pair(outer: &(dyn Error + 'static), inner: &(dyn Error + 'static)) -> bool {
    use crate::bucket_init::generate::GenerateError;
    use crate::config::EventSettingsError;
    use crate::storage::admin::PurgeError;
    use crate::tls::ServerIdentityError;

    if let Some(PurgeError::Admin(cause)) = outer.downcast_ref() {
        return inner.downcast_ref().is_some_and(|e| std::ptr::eq(cause, e))
            && outer.to_string() == format!("bucket purge: {cause}");
    }
    let retained: Option<&dyn Error> =
        if let Some(GenerateError::Rejected(e)) = outer.downcast_ref() {
            Some(e)
        } else {
            match (outer.downcast_ref(), outer.downcast_ref()) {
                (Some(EventSettingsError::Endpoint(e)), _) => Some(e),
                (Some(EventSettingsError::Topic(e) | EventSettingsError::ObjectPrefix(e)), _) => {
                    Some(e)
                }
                (
                    _,
                    Some(
                        ServerIdentityError::Certificate(e)
                        | ServerIdentityError::PrivateKey(e)
                        | ServerIdentityError::Identity(e),
                    ),
                ) => Some(e),
                (_, Some(ServerIdentityError::Rejected(e))) => Some(e),
                _ => crate::storage::test_fixtures::claimed_catalog_source(outer),
            }
        };
    retained.is_some_and(|e| std::ptr::addr_eq(e, inner)) && outer.to_string() == inner.to_string()
}

fn upstream_repeat(outer: &(dyn Error + 'static), inner: &(dyn Error + 'static)) -> bool {
    match outer.downcast_ref::<rusqlite::Error>() {
        // Without a database message rusqlite displays the FFI error itself.
        Some(rusqlite::Error::SqliteFailure(ffi, None)) => inner
            .downcast_ref()
            .is_some_and(|source| std::ptr::eq(ffi, source)),
        // Column decoding appends the underlying conversion failure after the column and index.
        Some(rusqlite::Error::FromSqlConversionFailure(_, _, source)) => {
            (inner.is::<std::io::Error>() || inner.is::<serde_json::Error>())
                && std::ptr::addr_eq(source.as_ref() as &dyn Error, inner)
        }
        // Encoding a JSON parameter displays the serde error verbatim.
        Some(rusqlite::Error::ToSqlConversionFailure(source)) => {
            inner.is::<serde_json::Error>()
                && std::ptr::addr_eq(source.as_ref() as &dyn Error, inner)
        }
        _ => false,
    }
}
