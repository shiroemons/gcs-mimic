//! Rejections of request input shared by the protocol adapters.

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub(crate) struct InputError {
    pub(crate) kind: InputKind,
    pub(crate) message: String,
    /// A parameter with a wire location. Bucket resource members are named in the message.
    pub(crate) field: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputKind {
    Invalid,
    Parameter,
    FieldMaskSyntax,
    SessionProtocol,
    Required,
    Unsupported,
}

impl InputError {
    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self {
            kind: InputKind::Invalid,
            message: message.into(),
            field: None,
        }
    }

    pub(crate) fn parameter(message: impl Into<String>) -> Self {
        Self {
            kind: InputKind::Parameter,
            message: message.into(),
            field: None,
        }
    }

    pub(crate) fn field_mask_syntax(message: String) -> Self {
        Self {
            kind: InputKind::FieldMaskSyntax,
            field: Some("fields"),
            message,
        }
    }

    pub(crate) fn session_protocol(message: impl Into<String>) -> Self {
        Self {
            kind: InputKind::SessionProtocol,
            message: message.into(),
            field: None,
        }
    }

    pub(crate) fn unsupported_object(field: &str) -> Self {
        Self {
            kind: InputKind::Unsupported,
            message: unsupported_object_setting(field),
            field: None,
        }
    }

    pub(crate) fn missing(field: &str) -> Self {
        Self {
            kind: InputKind::Required,
            message: format!("Missing required {field}"),
            field: None,
        }
    }

    pub(crate) fn unsupported_bucket(field: &str) -> Self {
        Self {
            kind: InputKind::Unsupported,
            message: unsupported_bucket_setting(field),
            field: None,
        }
    }
}

/// A recognized bucket setting the emulator cannot apply, with the request that avoids it.
pub(crate) fn unsupported_bucket_setting(name: &str) -> String {
    format!(
        "gcs-mimic does not support bucket API setting {name}; omit this setting (for example, create a bucket with only name)."
    )
}

/// A recognized object setting the emulator cannot apply, with the request that avoids it.
pub(crate) fn unsupported_object_setting(name: &str) -> String {
    format!(
        "gcs-mimic does not support object API setting {name}; omit this option or header (for example, use projection=noAcl)."
    )
}

/// A recognized IAM policy input the emulator cannot apply, such as a basic role, with the
/// policy that avoids it. It names the policy input rather than a bucket setting, in the JSON
/// and gRPC APIs alike.
pub(crate) fn unsupported_iam_policy(input: &str) -> String {
    format!(
        "gcs-mimic does not support IAM policy {input}; omit it, for example use roles/storage.objectViewer with user: members"
    )
}

/// The remedy that accompanies [`unsupported_iam_policy`] where an error carries one.
pub(crate) const UNSUPPORTED_IAM_POLICY_REMEDY: &str =
    "Omit the unsupported IAM policy input; use roles/storage.objectViewer with user: members";
