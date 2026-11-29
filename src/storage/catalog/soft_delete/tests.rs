use super::*;

#[cfg(unix)]
mod durability;
mod expiry;

#[test]
fn soft_delete_expiry_reclaims_at_most_one_hundred_rows_and_rolls_back_errors() {
    let mut connection = Connection::open_in_memory().unwrap();
    connection.execute_batch("CREATE TABLE objects(bucket TEXT, name TEXT, generation INTEGER, blob_id TEXT PRIMARY KEY, soft_delete_time INTEGER, hard_delete_time INTEGER);
        CREATE TABLE pending_blob_deletions(blob_id TEXT PRIMARY KEY);
        WITH RECURSIVE entries(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM entries WHERE n < 201)
        INSERT INTO objects SELECT 'bucket', 'item', n, printf('%032x',n), 1, 10 FROM entries;
        INSERT INTO objects VALUES('other','item',202,'other',1,10),('bucket','later',203,'later',1,20);").unwrap();
    purge_expired(&mut connection, "bucket", UnixMicros(10)).unwrap();
    assert_eq!(
        connection
            .query_row(
                "SELECT count(*) FROM objects JOIN pending_blob_deletions USING(blob_id)",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    let remaining: i64 = connection
        .query_row("SELECT count(*) FROM objects", [], |row| row.get(0))
        .unwrap();
    let pending: i64 = connection
        .query_row("SELECT count(*) FROM pending_blob_deletions", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!((remaining, pending), (103, 100));
    connection.execute_batch("CREATE TRIGGER reject_expiry BEFORE DELETE ON objects BEGIN SELECT RAISE(ABORT,'expiry rejected'); END;").unwrap();
    assert!(purge_expired(&mut connection, "bucket", UnixMicros(10)).is_err());
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM objects", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        remaining
    );
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM pending_blob_deletions", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        pending
    );
}

#[test]
fn soft_delete_expiry_journals_exactly_the_deleted_rows() {
    let mut connection = Connection::open_in_memory().unwrap();
    connection.execute_batch("CREATE TABLE objects(bucket TEXT, name TEXT, generation INTEGER, blob_id TEXT PRIMARY KEY, soft_delete_time INTEGER, hard_delete_time INTEGER);
        CREATE TABLE pending_blob_deletions(blob_id TEXT PRIMARY KEY);
        WITH RECURSIVE entries(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM entries WHERE n < 201)
        INSERT INTO objects SELECT 'bucket', 'item', n, printf('%032x',n), 1, 10 FROM entries;
        CREATE TRIGGER change_expiry AFTER INSERT ON pending_blob_deletions BEGIN UPDATE objects SET hard_delete_time=20 WHERE blob_id=NEW.blob_id; END;").unwrap();
    purge_expired(&mut connection, "bucket", UnixMicros(10)).unwrap();
    assert_eq!(
        connection
            .query_row(
                "SELECT count(*) FROM objects JOIN pending_blob_deletions USING(blob_id)",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM objects", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        101
    );
    connection.execute_batch("CREATE TRIGGER reject_journal BEFORE INSERT ON pending_blob_deletions BEGIN SELECT RAISE(ABORT,'journal rejected'); END;").unwrap();
    assert!(purge_expired(&mut connection, "bucket", UnixMicros(10)).is_err());
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM objects", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        101
    );
}
