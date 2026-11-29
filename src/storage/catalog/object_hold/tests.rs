use super::*;
use rusqlite::Connection;

mod release;

fn legacy() -> Connection {
    let connection = Connection::open_in_memory().unwrap();
    connection
        .execute_batch(
            "CREATE TABLE objects (
                name TEXT,
                event_based_hold INTEGER NOT NULL DEFAULT 0 CHECK(event_based_hold IN (0, 1)),
                temporary_hold INTEGER NOT NULL DEFAULT 0 CHECK(temporary_hold IN (0, 1)));
             INSERT INTO objects VALUES ('plain', 0, 0), ('temporary', 0, 1), ('event', 1, 0);
             PRAGMA user_version = 47;",
        )
        .unwrap();
    connection
}

fn states(connection: &Connection) -> Vec<(String, Option<bool>, Option<bool>)> {
    connection
        .prepare("SELECT name, temporary_hold, temporary_hold_released, event_based_hold, event_based_hold_released FROM objects ORDER BY name")
        .unwrap()
        .query_map([], |row| {
            Ok((row.get(0)?, read(row, 1, 2)?.as_bool(), read(row, 3, 4)?.as_bool()))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Existing 0 rows become unset and 1 rows stay held; the migration is atomic.
#[test]
fn migration_reads_legacy_rows_as_unset_or_held_and_retries_after_rollback() {
    let mut connection = legacy();
    {
        let transaction = connection.transaction().unwrap();
        transaction.execute_batch(SCHEMA).unwrap();
        transaction.rollback().unwrap();
    }
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 47);
    let transaction = connection.transaction().unwrap();
    transaction.execute_batch(SCHEMA).unwrap();
    transaction.commit().unwrap();
    assert_eq!(
        states(&connection),
        [
            ("event".into(), None, Some(true)),
            ("plain".into(), None, None),
            ("temporary".into(), Some(true), None),
        ]
    );
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 48);
}

#[test]
fn released_state_round_trips_and_conflicting_flags_are_refused() {
    let connection = legacy();
    connection.execute_batch(SCHEMA).unwrap();
    for (state, name) in [
        (None, "plain"),
        (Some(false), "event"),
        (Some(true), "temporary"),
    ] {
        let columns = HoldColumns::from(Hold::from(state));
        connection
            .execute(
                "UPDATE objects SET temporary_hold = ?1, temporary_hold_released = ?2 WHERE name = ?3",
                rusqlite::params![columns.held, columns.released, name],
            )
            .unwrap();
    }
    let temporary: Vec<_> = states(&connection).into_iter().map(|row| row.1).collect();
    assert_eq!(temporary, [Some(false), None, Some(true)]);
    for rejected in [
        "UPDATE objects SET temporary_hold = 1, temporary_hold_released = 1",
        "UPDATE objects SET event_based_hold = 1, event_based_hold_released = 1",
        "UPDATE objects SET temporary_hold_released = 2",
    ] {
        assert!(connection.execute(rejected, []).is_err(), "{rejected}");
    }
}
