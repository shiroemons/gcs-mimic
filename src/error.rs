use std::error::Error;

/// An error and its causes on one line, skipping a cause that displays the same text as the
/// one above it.
pub(crate) struct Report<'a, E: ?Sized = dyn Error + 'static>(pub(crate) &'a E);

impl<'a> Report<'a> {
    pub(crate) fn chain(error: &'a (dyn Error + 'static)) -> Self {
        Self(error)
    }
}
impl std::fmt::Display for Report<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        #[cfg(test)]
        assert_distinct_causes(self.0);
        join(f, causes(self.0).map(ToString::to_string))
    }
}

pub(crate) fn join(
    output: &mut impl std::fmt::Write,
    messages: impl Iterator<Item = String>,
) -> std::fmt::Result {
    let mut previous = None;
    for message in messages {
        if previous.as_ref() == Some(&message) {
            continue;
        }
        if previous.is_some() {
            output.write_str(": ")?;
        }
        output.write_str(&message)?;
        previous = Some(message);
    }
    Ok(())
}

/// `error` and every error below it through `source()`, outermost first. An `io::Error` hands
/// over its payload's own source, not the payload: the payload's text is already its own, and
/// the decisions that need a failure's type read typed chains instead.
pub(crate) fn causes<'a>(
    error: &'a (dyn Error + 'static),
) -> impl Iterator<Item = &'a (dyn Error + 'static)> {
    std::iter::successors(Some(error), |&cause| cause.source())
}

#[cfg(test)]
pub(crate) use tests::distinct::assert_distinct_causes;

#[cfg(test)]
pub(crate) mod tests;
