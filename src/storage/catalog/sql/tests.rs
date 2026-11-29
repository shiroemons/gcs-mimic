use super::*;

mod write_tx;

#[test]
fn borrowed_blobs_keep_the_original_type_and_length_errors() {
    let connection = Connection::open_in_memory().unwrap();
    row(
        &connection,
        "SELECT x'6162' AS digest, 'ab' AS text, NULL AS missing",
        [],
        |row| {
            assert_eq!(blob(row, 0)?, b"ab");
            assert_eq!(fixed_blob::<2>(row, 0, "bad length")?, *b"ab");
            assert_eq!(
                optional_fixed_blob::<2>(row, 0, "bad length")?,
                Some(*b"ab")
            );
            assert_eq!(optional_fixed_blob::<2>(row, 2, "bad length")?, None);
            for index in [1, 2] {
                let original = row.get::<_, Vec<u8>>(index).unwrap_err();
                assert_eq!(blob(row, index).unwrap_err(), original);
            }
            let original = row.get::<_, Option<Vec<u8>>>(1).unwrap_err();
            assert_eq!(optional_blob(row, 1).unwrap_err(), original);
            let error = fixed_blob::<3>(row, 0, "bad length").unwrap_err();
            let rusqlite::Error::FromSqlConversionFailure(0, Type::Blob, cause) = error else {
                panic!("unexpected error: {error}");
            };
            assert_eq!(cause.to_string(), "bad length");
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn sql_enum_spellings_are_stable() {
    use super::super::{acl::BucketScope, hmac_keys::HmacKeyState, resumable::StoredState};
    use crate::bucket::{Location, LocationKind, StorageClass};

    fn check<T: FromSql + rusqlite::ToSql + Eq + std::fmt::Debug>(
        choices: &[(T, &str)],
        rejected: &str,
        message: &str,
    ) {
        use rusqlite::types::{FromSqlError, ToSqlOutput, ValueRef};
        for (choice, spelling) in choices {
            let text = ValueRef::Text(spelling.as_bytes());
            assert_eq!(choice.to_sql().unwrap(), ToSqlOutput::Borrowed(text));
            assert_eq!(&T::column_result(text).unwrap(), choice);
        }
        let error = T::column_result(ValueRef::Text(rejected.as_bytes())).unwrap_err();
        let FromSqlError::Other(error) = error else {
            panic!("{error:?}")
        };
        assert_eq!(error.to_string(), message);
        assert_eq!(
            T::column_result(ValueRef::Integer(1)),
            Err(FromSqlError::InvalidType)
        );
    }

    use StorageClass::*;
    check(
        &[
            (Standard, "STANDARD"),
            (Nearline, "NEARLINE"),
            (Coldline, "COLDLINE"),
            (Archive, "ARCHIVE"),
            (MultiRegional, "MULTI_REGIONAL"),
            (Regional, "REGIONAL"),
            (DurableReducedAvailability, "DURABLE_REDUCED_AVAILABILITY"),
        ],
        "RAPID",
        "invalid stored storage class",
    );
    check(
        &[
            (LocationKind::Region, "region"),
            (LocationKind::MultiRegion, "multi-region"),
            (LocationKind::DualRegion, "dual-region"),
        ],
        "Region",
        "invalid stored location type",
    );
    let us = Location::from_canonical("US").unwrap();
    check(&[(us, "US")], "us", "invalid stored bucket location");
    assert_eq!("us".parse::<Location>().unwrap(), us);
    check(
        &[
            (BucketScope::Bucket, "bucket"),
            (BucketScope::DefaultObject, "defaultObject"),
        ],
        "defaultobject",
        "invalid stored ACL scope",
    );
    check(
        &[
            (StoredState::Active, "ACTIVE"),
            (StoredState::Complete, "COMPLETE"),
            (StoredState::Cancelled, "CANCELLED"),
        ],
        "CANCELED",
        "invalid upload state",
    );
    check(
        &[
            (HmacKeyState::Active, "ACTIVE"),
            (HmacKeyState::Inactive, "INACTIVE"),
            (HmacKeyState::Deleted, "DELETED"),
        ],
        "active",
        "invalid HMAC key state",
    );
}

#[test]
fn unknown_stored_storage_class_is_catalog_corruption() {
    let connection = Connection::open_in_memory().unwrap();
    for class in ["unknown", "standard", "RAPID", ""] {
        let error = row(&connection, "SELECT ?1", [class], |row| {
            row.get::<_, crate::bucket::StorageClass>(0)
        })
        .unwrap_err();
        assert!(
            matches!(
                super::super::unavailable(error),
                crate::bucket::CatalogError::Corrupt(_)
            ),
            "{class}"
        );
    }
}

fn text_values<T: rusqlite::ToSql + FromSql + std::fmt::Debug + PartialEq>(values: &[(T, &str)]) {
    let connection = Connection::open_in_memory().unwrap();
    for (variant, text) in values {
        assert_eq!(
            scalar::<String>(&connection, "SELECT ?1", [variant]).unwrap(),
            *text
        );
        assert_eq!(
            &scalar::<T>(&connection, "SELECT ?1", [text]).unwrap(),
            variant
        );
    }
    let error = scalar::<T>(&connection, "SELECT 'bogus'", []).unwrap_err();
    assert!(matches!(
        error,
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, _)
    ));
    assert!(matches!(
        super::super::unavailable(error),
        crate::bucket::CatalogError::Corrupt(_)
    ));
}

fn integer_values<T: rusqlite::ToSql + FromSql + std::fmt::Debug + PartialEq>(
    values: &[(T, i64)],
    upper: i64,
) {
    let connection = Connection::open_in_memory().unwrap();
    for (variant, integer) in values {
        assert_eq!(
            scalar::<i64>(&connection, "SELECT ?1", [variant]).unwrap(),
            *integer
        );
        assert_eq!(
            &scalar::<T>(&connection, "SELECT ?1", [integer]).unwrap(),
            variant
        );
    }
    for invalid in [-1, upper] {
        let error = scalar::<T>(&connection, "SELECT ?1", [invalid]).unwrap_err();
        assert!(
            matches!(error, rusqlite::Error::IntegralValueOutOfRange(0, value) if value == invalid)
        );
        assert!(matches!(
            super::super::unavailable(error),
            crate::bucket::CatalogError::Corrupt(_)
        ));
    }
}

#[test]
fn stored_enum_values_keep_the_catalog_format() {
    use crate::bucket::{Location, LocationKind, StorageClass};
    use crate::storage::catalog::hmac_keys::HmacKeyState;
    text_values(&[
        (StorageClass::Standard, "STANDARD"),
        (StorageClass::Nearline, "NEARLINE"),
        (StorageClass::Coldline, "COLDLINE"),
        (StorageClass::Archive, "ARCHIVE"),
        (StorageClass::MultiRegional, "MULTI_REGIONAL"),
        (StorageClass::Regional, "REGIONAL"),
        (
            StorageClass::DurableReducedAvailability,
            "DURABLE_REDUCED_AVAILABILITY",
        ),
    ]);
    text_values(&[
        (LocationKind::Region, "region"),
        (LocationKind::DualRegion, "dual-region"),
        (LocationKind::MultiRegion, "multi-region"),
    ]);
    text_values(
        &["US", "ASIA-NORTHEAST1", "NAM4"].map(|name| (name.parse::<Location>().unwrap(), name)),
    );
    text_values(&[
        (HmacKeyState::Active, "ACTIVE"),
        (HmacKeyState::Inactive, "INACTIVE"),
        (HmacKeyState::Deleted, "DELETED"),
    ]);
    {
        use crate::storage::catalog::resumable::StoredState;
        text_values(&[
            (StoredState::Active, "ACTIVE"),
            (StoredState::Complete, "COMPLETE"),
            (StoredState::Cancelled, "CANCELLED"),
        ]);
    }
    integer_values(
        &[
            (crate::bucket::PublicAccessPrevention::Inherited, 0),
            (crate::bucket::PublicAccessPrevention::Enforced, 1),
        ],
        2,
    );
    integer_values(
        &[
            (crate::auth::PublicAccess::Allowed, 0),
            (crate::auth::PublicAccess::Prevented, 1),
        ],
        2,
    );
}

#[test]
fn unsigned_sql_values_preserve_bounds_without_wrapping() {
    let connection = Connection::open_in_memory().unwrap();
    for value in [0, u64::try_from(i64::MAX).unwrap()] {
        assert_eq!(
            scalar::<u64>(&connection, "SELECT ?1", [value]).unwrap(),
            value
        );
    }
    assert!(matches!(
        scalar::<u64>(&connection, "SELECT -1", []),
        Err(rusqlite::Error::IntegralValueOutOfRange(0, -1))
    ));
    assert!(matches!(
        scalar::<usize>(&connection, "SELECT -1", []),
        Err(rusqlite::Error::IntegralValueOutOfRange(0, -1))
    ));
    assert!(scalar::<u64>(&connection, "SELECT ?1", [u64::MAX]).is_err());
    if usize::BITS == 64 {
        assert!(scalar::<usize>(&connection, "SELECT ?1", [usize::MAX]).is_err());
    }
}
#[test]
fn cached_statements_preserve_missing_rows_nulls_and_rollback() {
    let mut connection = Connection::open_in_memory().unwrap();
    exec_on_writer(
        &mut connection,
        "CREATE TABLE values_for_test (value INTEGER)",
        [],
    )
    .unwrap();
    assert_eq!(
        optional_scalar::<i64>(&connection, "SELECT value FROM values_for_test", []).unwrap(),
        None
    );
    assert!(matches!(
        scalar::<i64>(&connection, "SELECT value FROM values_for_test", []),
        Err(rusqlite::Error::QueryReturnedNoRows)
    ));
    assert_eq!(
        exec_on_writer(
            &mut connection,
            "INSERT INTO values_for_test VALUES (?1)",
            [None::<i64>]
        )
        .unwrap(),
        1
    );
    assert_eq!(
        optional_scalar::<Option<i64>>(&connection, "SELECT value FROM values_for_test", [])
            .unwrap(),
        Some(None)
    );
    {
        let transaction = immediate(&mut connection).unwrap();
        exec(&transaction, "UPDATE values_for_test SET value = ?1", [42]).unwrap();
        assert_eq!(
            scalar::<i64>(&transaction, "SELECT value FROM values_for_test", []).unwrap(),
            42
        );
    }
    assert_eq!(
        scalar::<Option<i64>>(&connection, "SELECT value FROM values_for_test", []).unwrap(),
        None
    );
    assert!(optional_scalar::<i64>(&connection, "SELECT value FROM missing_table", []).is_err());
    validate(&connection, "SELECT 1", "invalid state").unwrap();
    assert!(
        matches!(validate(&connection, "SELECT 0", "invalid state"), Err(crate::bucket::CatalogError::Unavailable(cause)) if cause == "invalid state")
    );
}
