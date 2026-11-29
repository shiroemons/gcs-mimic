use super::*;
use crate::auth::{Permission, PublicAccess};

/// A connection without tables, so any read of the bucket ACL fails: a check that passes on it
/// decided without reading that ACL.
fn without_tables() -> Connection {
    Connection::open_in_memory().unwrap()
}

fn anonymous(permission: Permission) -> BucketAccess {
    BucketAccess::Policy {
        identity: None,
        permission,
        project: Some("project".into()),
    }
}

fn granting(role: &str) -> Policy {
    let bindings = format!(r#"[{{"role":"{role}","members":["allUsers"]}}]"#);
    Policy::from_stored(&bindings, "CAE=".into()).unwrap()
}

#[test]
fn only_a_replacement_asks_the_bucket_acl_whether_the_caller_may_delete() {
    let connection = without_tables();
    let viewer = granting("roles/storage.objectViewer");
    let settings = || Ok((&viewer, PublicAccess::Allowed));
    let read = anonymous(Permission::ObjectsGet);
    assert_eq!(
        check_access_with(&connection, "bucket", "project", &read, settings),
        Ok(())
    );
    // The IAM policy grants no delete, so the answer falls through to the bucket ACL.
    assert!(check_replacement_with(&connection, "bucket", "project", &read, settings).is_err());

    let admin = granting("roles/storage.objectAdmin");
    let write = anonymous(Permission::ObjectsCreate);
    assert_eq!(
        check_replacement_with(&connection, "bucket", "project", &write, || {
            Ok((&admin, PublicAccess::Allowed))
        }),
        Ok(DeletePermission::Granted)
    );
}
