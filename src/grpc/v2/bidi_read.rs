use super::{
    Storage,
    mask::ReadMask,
    object_io::naming_object,
    pb,
    routing::{Admitted, Route},
    status::{read_failure, unsupported},
};
use crate::{
    auth::{self, Caller},
    bucket::BucketAccess,
    csek::CustomerKey,
    grpc::{
        generated::google::rpc::Status as RpcStatus,
        validate::{self, NegativeGeneration},
    },
    object::{ObjectConditions, ObjectError, ObjectRecord, generation::Generation},
    service::read_handles::{Handle, HandleToken},
    storage::{BlobError, Finality, FrameLimit, ObjectFrames, ObjectReader},
};
use bytes::Bytes;
use prost::Message;
use std::{
    collections::VecDeque,
    pin::Pin,
    task::{Context, Poll, ready},
    time::Duration,
};
use tonic::{Request, Response, Status, Streaming, codegen::tokio_stream::Stream};

const MAX_RANGES: usize = 100;
const HANDLE_TTL: Duration = Duration::from_mins(10);
const READ_ERROR_TYPE: &str = "type.googleapis.com/google.storage.v2.BidiReadObjectError";

struct Selected {
    record: ObjectRecord,
    reader: ObjectReader,
    size: u64,
    /// An appendable generation snapshot: reads stop at the size persisted when it was opened.
    finality: Finality,
}

fn project(access: &BucketAccess) -> Option<&str> {
    match access {
        BucketAccess::Policy { project, .. } => project.as_deref(),
        BucketAccess::Permissive | BucketAccess::Admin(_) => None,
    }
}

fn check_handle_project(expected: Option<&str>, access: &BucketAccess) -> Result<(), Status> {
    if expected != project(access) {
        return Err(Status::failed_precondition(
            "Read handle belongs to a different bucket owner; reopen without read_handle",
        ));
    }
    Ok(())
}

/// The object fields in BidiReadObject's first response. The deprecated `read_mask` defaults to
/// every field except `metadata.owner` and `metadata.acl`, and `*` means every field
/// (storage.proto lines 1183-1187); the `x-goog-fieldmask` header, which the proto names as the
/// field's alternative, takes `*` the same way. Any other mask is refused: the field's text,
/// copied from ReadObjectRequest, names a response field BidiReadObjectResponse does not have,
/// so which response paths a mask selects is undefined.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum MetadataFields {
    /// Every field except the ACL and the owner.
    Default,
    /// Every field, the ACL and the owner included.
    All,
}

/// A read mask other than the default and `*`.
struct UnsupportedReadMask;

impl TryFrom<ReadMask<'_>> for MetadataFields {
    type Error = UnsupportedReadMask;

    fn try_from(mask: ReadMask<'_>) -> Result<Self, Self::Error> {
        match mask {
            ReadMask::Default => Ok(Self::Default),
            ReadMask::Wildcard => Ok(Self::All),
            ReadMask::MixedWildcard(_) | ReadMask::Paths(_) => Err(UnsupportedReadMask),
        }
    }
}

impl From<MetadataFields> for ReadMask<'static> {
    fn from(fields: MetadataFields) -> Self {
        match fields {
            MetadataFields::Default => Self::Default,
            MetadataFields::All => Self::Wildcard,
        }
    }
}

/// What a valid `read_object_spec` selects.
#[derive(Debug, PartialEq, Eq)]
struct ReadSpec {
    /// The generation to read, or `None` for the live object.
    generation: Option<Generation>,
    /// The object fields the spec's `read_mask` selects.
    fields: MetadataFields,
}

#[expect(
    deprecated,
    reason = "the deprecated read_mask field is still documented, so it is read and checked"
)]
fn validate_spec(spec: &pb::BidiReadObjectSpec) -> Result<ReadSpec, Status> {
    const MESSAGE: &str =
        "Generation conditions must be nonnegative; use generation 0 for the live object";
    const REFUSED: &str = "BidiReadObject routing_token or read_mask";
    let generation = validate::selected_generation(spec.generation)
        .map_err(|NegativeGeneration| Status::invalid_argument(MESSAGE))?;
    // Negative condition values are compared like any other value, as GetObject and ReadObject
    // do (recorded 2026-11-18, case grpc-probe-inferred-conditions). Not recorded for
    // BidiReadObject itself; inferred from those two reads of the same object.
    let Ok(fields) = MetadataFields::try_from(ReadMask::from(spec.read_mask.as_ref())) else {
        return Err(unsupported(REFUSED));
    };
    if spec
        .routing_token
        .as_ref()
        .is_some_and(|token| !token.is_empty())
    {
        return Err(unsupported(REFUSED));
    }
    if spec.read_handle.is_some()
        && (spec.if_generation_match.is_some()
            || spec.if_generation_not_match.is_some()
            || spec.if_metageneration_match.is_some()
            || spec.if_metageneration_not_match.is_some())
    {
        return Err(unsupported(
            "BidiReadObject preconditions with read_handle; reopen without read_handle to apply conditions",
        ));
    }
    Ok(ReadSpec { generation, fields })
}

/// The object fields the `x-goog-fieldmask` header selects, which only `*` may name.
fn header_fields(metadata: &tonic::metadata::MetadataMap) -> Result<MetadataFields, Status> {
    match metadata.get("x-goog-fieldmask") {
        None => Ok(MetadataFields::Default),
        Some(mask) if mask == "*" => Ok(MetadataFields::All),
        Some(_) => Err(unsupported("BidiReadObject x-goog-fieldmask")),
    }
}

impl Storage {
    async fn resume_read_handle(
        &self,
        spec: &pb::BidiReadObjectSpec,
        generation: Option<Generation>,
        access: &BucketAccess,
        caller: Option<Caller<'_>>,
        key: Option<CustomerKey>,
    ) -> Result<(Selected, HandleToken), Status> {
        let handle = spec.read_handle.as_ref().ok_or_else(|| {
            Status::invalid_argument("Missing read_handle; reopen without read_handle")
        })?;
        let object_key = self.object_key(&spec.bucket, &spec.object)?;
        let (bucket, object) = object_key.parts();
        let entry = self
            .state
            .grpc_read_handles
            .find(&handle.handle, self.state.clock.now())
            .ok_or_else(|| {
                Status::failed_precondition(
                    "Read handle is unknown or expired; reopen without read_handle",
                )
            })?;
        check_handle_project(entry.project.as_deref(), access)?;
        if entry.bucket != bucket
            || entry.name != object
            || generation.is_some_and(|generation| generation.get() != entry.generation)
        {
            return Err(Status::invalid_argument(
                "Read handle does not match bucket, object or generation; use the original object or reopen without read_handle",
            ));
        }
        let target = object_key.into_target(Some(entry.generation));
        let (record, mut reader, _) = self
            .state
            .catalog
            .open_readable(target, Default::default(), access, key)
            .await
            .map_err(|error| {
                // A wrong or missing key is the caller's mistake, not a sign the snapshot is
                // gone, so only a vanished object invalidates the handle.
                if matches!(
                    error,
                    ObjectError::ObjectNotFound | ObjectError::BucketNotFound
                ) {
                    self.state.grpc_read_handles.remove(entry.token);
                }
                super::access_status(naming_object(bucket, object)(error), caller)
            })?;
        let size = record.size.min(entry.size);
        reader.set_range(0, size).map_err(read_failure)?;
        Ok((
            Selected {
                record,
                reader,
                size,
                finality: entry.finality,
            },
            entry.token,
        ))
    }

    pub(super) async fn bidi_read_object(
        &self,
        request: Request<Streaming<pb::BidiReadObjectRequest>>,
        caller: Option<Caller<'_>>,
    ) -> Result<Response<BidiReadObjectStream>, Status> {
        let header_fields = header_fields(request.metadata())?;
        let (_, extensions, mut input) = request.into_parts();
        let first = input.message().await?.ok_or_else(|| {
            Status::invalid_argument(
                "First message must contain read_object_spec; specify bucket and object",
            )
        })?;
        let spec = first.read_object_spec.ok_or_else(|| {
            Status::invalid_argument(
                "First message requires read_object_spec; specify bucket and object",
            )
        })?;
        let ReadSpec { generation, fields } = validate_spec(&spec)?;
        // `*` in either the field or the header selects every field.
        let fields = fields.max(header_fields);
        // Real Cloud Storage refused BidiReadObject for the test project, so nothing was
        // recorded. These rules are local decisions that mirror ReadObject, and a resumed
        // read must repeat its key because a handle never stores one.
        let key = super::customer_key::key(spec.common_object_request_params.as_ref())?;
        Admitted::of(&extensions)?.compare(&[Route::Bucket(Some(spec.bucket.as_str()))])?;
        let object_key = self.object_key(&spec.bucket, &spec.object)?;
        let (bucket, object) = object_key.parts();
        let access = self.access(caller, bucket, auth::OBJECTS_GET).await?;
        let resumed = spec.read_handle.is_some();
        let (selected, token) = if resumed {
            self.resume_read_handle(&spec, generation, &access, caller, key)
                .await?
        } else {
            let conditions = ObjectConditions::from(&spec);
            let target = object_key.into_target(generation.map(Generation::get));
            let (record, reader, finality) = self
                .state
                .catalog
                .open_readable(target, conditions, &access, key)
                .await
                .map_err(|e| super::access_status(naming_object(bucket, object)(e), caller))?;
            let selected = Selected {
                size: record.size,
                record,
                reader,
                finality,
            };
            let token = HandleToken::random()
                .map_err(|_| Status::internal("Cannot create read handle; retry the read"))?;
            let now = self.state.clock.now();
            let expires = now.checked_add(HANDLE_TTL).ok_or_else(|| {
                Status::internal("Cannot issue read handle: clock exceeds supported range")
            })?;
            self.state.grpc_read_handles.insert(
                Handle {
                    token,
                    bucket: bucket.into(),
                    name: object.into(),
                    generation: selected.record.generation.get(),
                    size: selected.size,
                    finality,
                    expires,
                    project: project(&access).map(str::to_owned),
                },
                now,
            );
            (selected, token)
        };
        let mut ranges = VecDeque::new();
        add_ranges(&mut ranges, &first.read_ranges, selected.size)
            .map_err(|failure| failure.into_status(queued_ids(&ranges)))?;
        let initial = pb::BidiReadObjectResponse {
            metadata: if resumed {
                None
            } else {
                Some(
                    self.first_read_metadata(
                        caller,
                        &selected.record,
                        selected.finality,
                        fields.into(),
                    )
                    .await?,
                )
            },
            read_handle: Some(pb::BidiReadHandle {
                handle: token.as_bytes().to_vec(),
            }),
            ..Default::default()
        };
        Ok(Response::new(BidiReadObjectStream {
            first: Some(initial),
            input,
            input_ended: false,
            ranges,
            reader: selected.reader,
            size: selected.size,
            turn: Turn::Between,
        }))
    }
}

/// BidiReadObject's responses, read when tonic polls for the next one, as ReadObject's are.
/// HTTP/2 polls only when it can send more, so its flow control bounds what is read, and a read
/// that panics resets the stream instead of ending it as if every range had been sent. A task
/// feeding a channel would hold responses beside the one being written, and its panic would need
/// handling of its own.
pub(crate) struct BidiReadObjectStream {
    /// The object's metadata and the read handle, which precede any data.
    first: Option<pb::BidiReadObjectResponse>,
    input: Streaming<pb::BidiReadObjectRequest>,
    /// The client has closed its side, so the stream ends once the queue is empty.
    input_ended: bool,
    ranges: VecDeque<pb::ReadRange>,
    /// The selected generation, which every range reads.
    reader: ObjectReader,
    /// The size ranges resolve against; an appendable snapshot stops at the size persisted when
    /// it was opened.
    size: u64,
    turn: Turn,
}

/// What the stream does when it is polled next.
enum Turn {
    /// Take the requests that have arrived, then start a frame of the range at the front of the
    /// queue.
    Between,
    /// Finish reading a frame of this range, which left the queue when the frame started.
    Reading(pb::ReadRange, ObjectFrames),
    /// Nothing: the stream has sent its last response.
    Ended,
}

const LATE_SPEC: &str =
    "read_object_spec is only allowed in the first message; send only read_ranges afterward";

impl Stream for BidiReadObjectStream {
    type Item = Result<pb::BidiReadObjectResponse, Status>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if let Some(first) = this.first.take() {
            return Poll::Ready(Some(Ok(first)));
        }
        Poll::Ready(match ready!(this.poll_data(cx)) {
            Ok(data) => data.map(Ok),
            Err(failure) => Some(Err(failure.into_status(queued_ids(&this.ranges)))),
        })
    }
}

impl BidiReadObjectStream {
    /// The next data message, or `None` once the input has ended and every range is sent. One
    /// frame of one range is read at a time, so ranges take turns message by message.
    fn poll_data(
        &mut self,
        cx: &mut Context<'_>,
    ) -> Poll<Result<Option<pb::BidiReadObjectResponse>, ReadFailure>> {
        // Each path that goes on sets the next turn, so a failure stays the last response.
        let (range, mut frames) = match std::mem::replace(&mut self.turn, Turn::Ended) {
            Turn::Ended => return Poll::Ready(Ok(None)),
            Turn::Reading(range, frames) => (range, frames),
            Turn::Between => {
                self.take_arrived_requests(cx)?;
                let Some(range) = self.ranges.pop_front() else {
                    if self.input_ended {
                        return Poll::Ready(Ok(None));
                    }
                    // The input's poll registered the waker for the next request.
                    self.turn = Turn::Between;
                    return Poll::Pending;
                };
                (range, self.frames_of(range)?)
            }
        };
        let Poll::Ready(frame) = frames.poll_next(cx, FrameLimit::Grpc) else {
            self.turn = Turn::Reading(range, frames);
            return Poll::Pending;
        };
        let content = match frame {
            Some(frame) => frame.map_err(|error| ReadFailure::read(range.read_id, error))?,
            // A range with no bytes left still gets one message, which ends it.
            None => Bytes::new(),
        };
        self.turn = Turn::Between;
        Poll::Ready(Ok(Some(self.data_message(range, content))))
    }

    /// Queues the requests that have already arrived, until [`MAX_RANGES`] descriptors wait, so
    /// a read never waits for input while ranges are queued. A request still on its way registers
    /// the waker, which a stream with nothing left to read then waits on.
    fn take_arrived_requests(&mut self, cx: &mut Context<'_>) -> Result<(), ReadFailure> {
        while !self.input_ended && self.ranges.len() < MAX_RANGES {
            let Poll::Ready(request) = Pin::new(&mut self.input).poll_next(cx) else {
                break;
            };
            match request.transpose().map_err(ReadFailure::stream)? {
                Some(request) if request.read_object_spec.is_some() => {
                    return Err(ReadFailure::stream(Status::invalid_argument(LATE_SPEC)));
                }
                Some(request) => add_ranges(&mut self.ranges, &request.read_ranges, self.size)?,
                None => self.input_ended = true,
            }
        }
        Ok(())
    }

    /// The frames of what `range` has left, at most 256 KiB each, as ReadObject sends them.
    fn frames_of(&self, range: pb::ReadRange) -> Result<ObjectFrames, ReadFailure> {
        // A queued range was resolved against the size, so neither value is negative.
        let offset = range.read_offset.cast_unsigned();
        self.reader
            .range_reader(offset, range.read_length.cast_unsigned())
            .map(ObjectFrames::from)
            .map_err(|error| ReadFailure::read(range.read_id, error))
    }

    /// The message that carries `content`, the next bytes of `range`. A range with bytes left
    /// goes to the back of the queue, so the ranges take turns.
    fn data_message(
        &mut self,
        mut range: pb::ReadRange,
        content: Bytes,
    ) -> pb::BidiReadObjectResponse {
        let read_offset = range.read_offset;
        // A frame holds at most 256 KiB; widening the signed pointer-sized length cannot fail.
        let read_length = content.len().cast_signed() as i64;
        range.read_offset += read_length;
        range.read_length -= read_length;
        let range_end = range.read_length == 0;
        if !range_end {
            self.ranges.push_back(range);
        }
        pb::BidiReadObjectResponse {
            object_data_ranges: vec![pb::ObjectRangeData {
                checksummed_data: Some(pb::ChecksummedData {
                    crc32c: Some(crc32c::crc32c(&content)),
                    content,
                }),
                read_range: Some(pb::ReadRange {
                    read_offset,
                    read_length,
                    read_id: range.read_id,
                }),
                range_end,
            }],
            ..Default::default()
        }
    }
}

const RANGE_ERROR: &str = "Range exceeds object size or has negative read_length; use offset 0 and read_length 0 to read the object";

/// A range's own failure, reported in `BidiReadObjectError.read_range_errors`.
#[derive(Clone, Debug)]
struct RangeFailure {
    read_id: i64,
    code: tonic::Code,
    message: String,
}

impl RangeFailure {
    fn to_proto(&self) -> pb::ReadRangeError {
        pb::ReadRangeError {
            read_id: self.read_id,
            status: Some(RpcStatus {
                code: self.code as i32,
                message: self.message.clone(),
                details: vec![],
            }),
        }
    }
}

/// A BidiReadObject failure before it is encoded: the stream's status, the range that caused
/// it, and the IDs a rejected message submitted after it, which never reached the queue.
struct ReadFailure {
    status: Status,
    failed: Option<RangeFailure>,
    unqueued: Vec<i64>,
}

impl ReadFailure {
    /// A failure of the stream itself, which leaves every queued range unfinished.
    fn stream(status: Status) -> Self {
        Self {
            status,
            failed: None,
            unqueued: Vec::new(),
        }
    }

    /// A submitted range the queue refused; the stream fails with the range's code and message.
    fn rejected(failed: RangeFailure, unqueued: Vec<i64>) -> Self {
        Self {
            status: Status::new(failed.code, failed.message.clone()),
            failed: Some(failed),
            unqueued,
        }
    }

    /// A queued range whose bytes could not be read; the stream fails with the read's status.
    fn read(read_id: i64, error: BlobError) -> Self {
        let status = read_failure(error);
        let failed = RangeFailure {
            read_id,
            code: status.code(),
            message: status.message().to_owned(),
        };
        Self {
            status,
            failed: Some(failed),
            unqueued: Vec::new(),
        }
    }

    /// The stream's final status. Existing details survive (for example an `ErrorInfo`), the
    /// outer code and message are repeated in `google.rpc.Status`, and every unfinished ID the
    /// failed one does not cover is reported ABORTED, in the order failed, queued, unqueued.
    fn into_status(self, queued: impl Iterator<Item = i64>) -> Status {
        let Self {
            status,
            failed,
            unqueued,
        } = self;
        let mut rpc = RpcStatus::decode(status.details()).unwrap_or_default();
        rpc.code = status.code() as i32;
        rpc.message = status.message().into();
        let index = rpc
            .details
            .iter()
            .position(|detail| detail.type_url == READ_ERROR_TYPE);
        let mut detail = index
            .and_then(|index| rpc.details.get(index))
            .and_then(|detail| pb::BidiReadObjectError::decode(detail.value.as_slice()).ok())
            .unwrap_or_default();
        let mut ids = detail
            .read_range_errors
            .iter()
            .map(|range| range.read_id)
            .collect::<std::collections::BTreeSet<_>>();
        if let Some(failed) = failed
            && ids.insert(failed.read_id)
        {
            detail.read_range_errors.push(failed.to_proto());
        }
        for read_id in queued.chain(unqueued) {
            if ids.insert(read_id) {
                let aborted = RangeFailure {
                    read_id,
                    code: tonic::Code::Aborted,
                    message: "Read stream failed before this range completed; retry the range"
                        .into(),
                };
                detail.read_range_errors.push(aborted.to_proto());
            }
        }
        if detail.read_range_errors.is_empty() {
            return status;
        }
        let detail = prost_types::Any {
            type_url: READ_ERROR_TYPE.into(),
            value: detail.encode_to_vec(),
        };
        if let Some(existing) = index.and_then(|index| rpc.details.get_mut(index)) {
            *existing = detail;
        } else {
            rpc.details.push(detail);
        }
        Status::with_details_and_metadata(
            status.code(),
            status.message(),
            rpc.encode_to_vec().into(),
            status.metadata().clone(),
        )
    }
}

fn queued_ids(queue: &VecDeque<pb::ReadRange>) -> impl Iterator<Item = i64> + '_ {
    queue.iter().map(|range| range.read_id)
}

/// Queues a message's ranges after resolving each against the object's size. A rejected range
/// fails the stream; the ranges it preceded in the message stay queued.
fn add_ranges(
    queue: &mut VecDeque<pb::ReadRange>,
    ranges: &[pb::ReadRange],
    size: u64,
) -> Result<(), ReadFailure> {
    if ranges.len() > MAX_RANGES {
        return Err(ReadFailure::stream(Status::invalid_argument(
            "At most 100 ranges are allowed per message; split read_ranges across multiple messages",
        )));
    }
    for (index, &range) in ranges.iter().enumerate() {
        let reject = |code, message: &str| {
            let failed = RangeFailure {
                read_id: range.read_id,
                code,
                message: message.into(),
            };
            let unqueued = ranges
                .iter()
                .skip(index + 1)
                .map(|range| range.read_id)
                .collect();
            ReadFailure::rejected(failed, unqueued)
        };
        if queue.iter().any(|pending| pending.read_id == range.read_id) {
            return Err(reject(
                tonic::Code::InvalidArgument,
                "Duplicate outstanding read_id; assign a different read_id to each range",
            ));
        }
        let out_of_range = || reject(tonic::Code::OutOfRange, RANGE_ERROR);
        // Both reasons get the same range error.
        let resolved =
            crate::grpc::validate::resolve_range(size, range.read_offset, range.read_length)
                .map_err(|_| out_of_range())?;
        queue.push_back(pb::ReadRange {
            read_offset: i64::try_from(resolved.start).map_err(|_| out_of_range())?,
            read_length: i64::try_from(resolved.len).map_err(|_| out_of_range())?,
            ..range
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod request_refusals;
