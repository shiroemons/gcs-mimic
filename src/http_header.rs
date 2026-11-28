//! Shared cardinality checks for HTTP fields whose callers accept at most one value.

use hyper::header::{AsHeaderName, HeaderMap, HeaderValue, ToStrError};

pub(crate) enum Sole<'a> {
    Absent,
    Value(&'a HeaderValue),
    Repeated,
}

pub(crate) fn sole(headers: &HeaderMap, name: impl AsHeaderName) -> Sole<'_> {
    let mut values = headers.get_all(name).iter();
    match (values.next(), values.next()) {
        (None, _) => Sole::Absent,
        (Some(value), None) => Sole::Value(value),
        (Some(_), Some(_)) => Sole::Repeated,
    }
}

#[derive(Clone, Copy, Debug, thiserror::Error)]
#[error("repeated HTTP field")]
pub(crate) struct Repeated;

#[derive(Debug, thiserror::Error)]
pub(crate) enum TextError {
    #[error(transparent)]
    Repeated(#[from] Repeated),
    #[error(transparent)]
    Invalid(#[from] ToStrError),
}

impl<'a> Sole<'a> {
    pub(crate) fn value(self) -> Result<Option<&'a HeaderValue>, Repeated> {
        match self {
            Self::Absent => Ok(None),
            Self::Value(value) => Ok(Some(value)),
            Self::Repeated => Err(Repeated),
        }
    }

    /// The field's one value as visible text. A repeated field is refused as repeated without
    /// reading either value, because it is ambiguous whatever its values say, so every route
    /// names the same failure for the same request.
    pub(crate) fn text(self) -> Result<Option<&'a str>, TextError> {
        match self.value()? {
            Some(value) => Ok(Some(value.to_str()?)),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests;
