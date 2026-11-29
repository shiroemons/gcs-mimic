use super::*;
use crate::storage::catalog::connection::SerializedRead;

mod group_commit;
pub(in crate::storage::catalog) use group_commit::CommitQueue;

enum CommitOutcome {
    Published {
        record: ObjectRecord,
        retired: Retired,
        journaled: Journaled,
    },
    Replayed(ObjectRecord),
    Unchanged(ObjectRecord),
}

impl CommitOutcome {
    fn into_record(self) -> ObjectRecord {
        match self {
            Self::Published { record, .. } | Self::Replayed(record) | Self::Unchanged(record) => {
                record
            }
        }
    }
}

/// The streamed body's size and the digests every object stores.
#[derive(Debug)]
pub(in crate::storage::catalog) struct UploadedBody {
    pub(in crate::storage::catalog) size: u64,
    pub(in crate::storage::catalog) md5: [u8; 16],
    pub(in crate::storage::catalog) crc32c: u32,
}

/// An upload that a retry with the same idempotency token can replay. Only the replay
/// fingerprint compares SHA-256, so a body is hashed with it only when a token was sent.
struct ReplayedUpload {
    replay: super::super::upload_replay::UploadReplay,
    sha256: [u8; 32],
}

impl ReplayedUpload {
    /// Pairs `replay` with the SHA-256 of the body that was streamed through `body`.
    fn new(
        replay: super::super::upload_replay::UploadReplay,
        body: ring::digest::Context,
    ) -> Result<Self, ObjectError> {
        let sha256 = body
            .finish()
            .as_ref()
            .try_into()
            .map_err(object_unavailable)?;
        Ok(Self { replay, sha256 })
    }
}

/// Everything a single-request upload commits once its blob is durable.
struct UploadCommit {
    backend: crate::config::Backend,
    bucket: String,
    name: String,
    content_type: String,
    metadata: ObjectMetadataUpdate,
    conditions: ObjectConditions,
    access: BucketAccess,
    principals: Option<super::super::principals::Profile>,
    mode: super::super::admin::PublishMode,
    identity: PublishIdentity,
    owner: OwnerAssignment,
    replay: Option<ReplayedUpload>,
    clock: Arc<dyn Clock>,
    blob_id: BlobId,
    body: UploadedBody,
}

pub(in crate::storage::catalog) enum OwnerAssignment {
    Request,
    Preserve(Option<crate::object::owner::ObjectOwner>),
    Unknown,
}

/// The authority that fixes a publication's generation and timestamps.
#[derive(Clone, Copy)]
pub(in crate::storage::catalog) enum PublishIdentity {
    Assigned,
    /// Admin publication validates imported identities against their request before admission.
    Imported(super::super::admin::ImportedIdentity),
    Reserved(super::super::appendable::ReservedGeneration),
}

impl PublishIdentity {
    fn assignment(self) -> GenerationAssignment {
        match self {
            Self::Assigned => GenerationAssignment::Automatic,
            Self::Imported(identity) => identity.generation().map_or(
                GenerationAssignment::Automatic,
                GenerationAssignment::Imported,
            ),
            Self::Reserved(reserved) => GenerationAssignment::Imported(reserved.generation()),
        }
    }

    fn timestamps(self) -> Option<(std::time::SystemTime, std::time::SystemTime)> {
        match self {
            Self::Assigned => None,
            Self::Imported(identity) => Some((identity.time_created(), identity.updated())),
            Self::Reserved(reserved) => Some((reserved.time_created(), reserved.updated())),
        }
    }

    fn checks_past_retention(self) -> bool {
        matches!(self, Self::Assigned)
    }

    fn retires_appendable(self) -> bool {
        !matches!(self, Self::Assigned)
    }
}

impl UploadCommit {
    fn key(&self) -> ObjectKey<'_> {
        ObjectKey::from_parts_unchecked(&self.bucket, &self.name)
    }

    /// Identifies the request for upload replay: target, metadata, conditions and body.
    fn fingerprint(&self, sha256: [u8; 32]) -> Result<[u8; 32], ObjectError> {
        super::super::upload_replay::UploadFingerprint {
            bucket: &self.bucket,
            name: &self.name,
            content_type: &self.content_type,
            metadata: &self.metadata,
            conditions: self.conditions,
            size: self.body.size,
            sha256,
        }
        .digest()
    }

    fn record(
        &self,
        generation: crate::object::Generation,
        defaults: PublicationDefaults,
    ) -> Result<ObjectRecord, ObjectError> {
        let time = defaults.time;
        let mut record = defaults.record(
            ObjectTarget::new(&self.bucket, &self.name, generation),
            self.content_type.clone(),
            self.body.size,
            Hashes {
                md5: self.body.md5,
                crc32c: self.body.crc32c,
            },
        );
        if self.identity.checks_past_retention() {
            self.metadata.reject_past_retention(time)?;
        }
        self.metadata.clone().apply(&mut record)?;
        if let Some((created, updated)) = self.identity.timestamps() {
            record.time_created = created;
            record.updated = updated;
        }
        Ok(record)
    }

    /// Publishes the upload inside `transaction`, or returns the replayed or unchanged record.
    /// The caller commits; [`group_commit`] shares one transaction between queued uploads.
    fn apply(&self, transaction: &sql::WriteTx<'_>) -> Result<CommitOutcome, ObjectError> {
        let now = PublicationTime::read(self.clock.as_ref())?;
        let authority = BucketAuthority::load(transaction, &self.bucket, &self.access)?;
        let micros = now.micros;
        let replay = self
            .replay
            .as_ref()
            .map(|replayed| {
                self.fingerprint(replayed.sha256)
                    .map(|fingerprint| (&replayed.replay, fingerprint))
            })
            .transpose()?;
        if let Some((replay, fingerprint)) = &replay {
            replay.check_incarnation(transaction, &self.bucket)?;
            if let Some(record) = replay.replay(transaction, micros, fingerprint)? {
                return Ok(CommitOutcome::Replayed(record));
            }
            super::super::upload_replay::make_room(transaction, micros)?;
        }
        let bucket = authority.publication?;
        let storage_class = bucket.storage_class(self.metadata.storage_class)?;
        let previous = bucket.lookup(transaction, self.key())?;
        // Rechecked under the write lock so a concurrent create cannot be overwritten.
        check_publication(
            previous.as_ref(),
            self.conditions,
            authority.overwrite,
            now.time,
        )?;
        let body = &self.body;
        if skip_same(
            self.mode,
            previous.as_ref(),
            body.size,
            body.md5,
            body.crc32c,
        ) {
            return previous
                .map(|stored| CommitOutcome::Unchanged(stored.record))
                .ok_or(ObjectError::ObjectNotFound);
        }
        let defaults = PublicationDefaults {
            storage_class,
            event_based_hold: bucket.default_event_hold,
            time: now.time,
            owner: match &self.owner {
                OwnerAssignment::Request => {
                    Some(bucket.owner(&self.access, self.principals.as_ref())?)
                }
                OwnerAssignment::Preserve(owner) => owner.clone(),
                OwnerAssignment::Unknown => None,
            },
        };
        let PublishedVersion {
            record, retired, ..
        } = publish_version(
            transaction,
            previous.as_ref(),
            &bucket,
            NewVersion {
                blob_id: self.blob_id,
                assignment: self.identity.assignment(),
                micros,
                notification_mode: NotificationMode::for_access(&self.access),
                owner_profile: self.principals.as_ref(),
                acl: super::super::acl::PublicationAcl::requested(&self.metadata.acl),
            },
            |generation| {
                let mut record = self.record(generation, defaults)?;
                inherit_metadata(self.mode, previous.as_ref(), &mut record);
                Ok(record)
            },
        )?;
        let appendable = self.finish_metadata(transaction, &record)?;
        if let Some((replay, fingerprint)) = &replay {
            replay.store(
                transaction,
                micros,
                fingerprint,
                &record,
                &self.access,
                None,
            )?;
        }
        // Every change of this upload is written by now, so a fault here shows whether its
        // savepoint, or the end of the whole transaction, undoes them.
        #[cfg(test)]
        fault::hit_transaction(transaction, Step::PublishUpload).map_err(object_unavailable)?;
        Ok(CommitOutcome::Published {
            record,
            retired,
            journaled: Journaled::from(retired) | appendable,
        })
    }

    fn finish_metadata(
        &self,
        transaction: &sql::WriteTx<'_>,
        record: &ObjectRecord,
    ) -> Result<Journaled, ObjectError> {
        super::super::admin::apply_acl(
            transaction,
            self.metadata.acl.entries(),
            &self.access,
            record,
        )?;
        // Only a reserved generation can match an appendable row.
        if self.identity.retires_appendable() {
            return super::super::appendable::retire_published(transaction, record, self.backend);
        }
        Ok(Journaled::NOTHING)
    }
}

impl Catalog {
    /// Runs an upload's catalog job. The job may fail with its own domain error; catalog and
    /// executor failures arrive as that error through [`ObjectError`].
    pub(in crate::storage::catalog) async fn run_upload<
        T: Send + 'static,
        E: From<ObjectError> + Send + 'static,
    >(
        &self,
        operation: impl FnOnce(&mut Connection) -> Result<T, E> + Send + 'static,
    ) -> Result<T, E> {
        let execution = self
            .0
            .writer
            .execution
            .clone()
            .acquire_owned()
            .await
            .map_err(|error| E::from(object_unavailable(error)))?;
        self.run_upload_admitted(execution, operation).await
    }

    pub(in crate::storage::catalog) async fn run_upload_admitted<
        T: Send + 'static,
        E: From<ObjectError> + Send + 'static,
    >(
        &self,
        execution: OwnedSemaphorePermit,
        operation: impl FnOnce(&mut Connection) -> Result<T, E> + Send + 'static,
    ) -> Result<T, E> {
        let inner = self.0.clone();
        self.0
            .writer
            .executor
            .run(move || {
                let _execution = execution;
                inner
                    .with_connection(operation)
                    .unwrap_or_else(|error| Err(E::from(ObjectError::from(error))))
            })
            .await
            .map_err(|error| E::from(object_unavailable(error)))?
    }

    /// Advisory check that also rejects a bucket or an overwrite the caller is not authorized
    /// for. Publication repeats every part of it inside its own transaction.
    pub(crate) async fn check_upload(
        &self,
        key: ObjectKey<'_>,
        conditions: ObjectConditions,
        access: &BucketAccess,
    ) -> Result<(), ObjectError> {
        let (bucket, name) = key.parts();
        let target = ObjectTarget::new(bucket, name, ());
        let access = access.clone();
        let clock = self.0.policy.clock.clone();
        self.run_serialized_read(SerializedRead::AdvisoryUpload, move |connection| {
            let snapshot = sql::read_snapshot(connection)?;
            check_upload_destination(&snapshot, target.key(), conditions, &access, clock.now())
                .map(drop)
        })
        .await
    }

    /// HTTP connection admission bounds streaming uploads.
    /// File I/O uses short Tokio filesystem jobs, never a blocking worker awaiting a body.
    #[cfg(test)]
    pub(crate) async fn put_object(
        &self,
        upload: ObjectUpload<'_>,
        body: mpsc::Receiver<Result<UploadChunk, io::Error>>,
    ) -> Result<ObjectRecord, ObjectError> {
        let permit = self
            .prepare_object_upload(upload.key, upload.conditions, &upload.access)
            .await?;
        self.put_object_prechecked(upload, body, permit).await
    }

    pub(crate) async fn prepare_object_upload(
        &self,
        key: ObjectKey<'_>,
        conditions: ObjectConditions,
        access: &BucketAccess,
    ) -> Result<UploadGuard, ObjectError> {
        let permit = self.wait_object_upload().await?;
        self.check_upload(key, conditions, access).await?;
        Ok(permit)
    }

    /// Admits an upload a client just started, once any exclusive job waiting or running is done.
    pub(crate) async fn wait_object_upload(&self) -> Result<UploadGuard, ObjectError> {
        let activity = self.await_activity(Work::New).await?;
        self.counted_upload(activity)
    }

    /// Admits the next step of work already under way, once any exclusive job running is done.
    /// It need not hold a lease: a copy holds none between its steps, while a rewrite does.
    pub(in crate::storage::catalog) async fn continue_object_upload(
        &self,
    ) -> Result<UploadGuard, ObjectError> {
        let activity = self.await_activity(Work::UnderWay).await?;
        self.counted_upload(activity)
    }

    /// Admits work whose caller already holds a lease, such as a session writer or a derived
    /// source. No exclusive job can run under that lease, so this never fails on one and needs no
    /// wait, which lets synchronous paths use it.
    pub(crate) fn admit_object_upload(&self) -> Result<UploadGuard, ObjectError> {
        self.counted_upload(self.activity()?)
    }

    fn counted_upload(&self, activity: Activity) -> Result<UploadGuard, ObjectError> {
        let mut uploads = crate::sync::lock(&self.0.admission.uploads);
        let task = self
            .0
            .shutdown
            .tasks
            .track()
            .ok_or_else(|| object_unavailable(crate::cause::BackendFailure::CatalogClosed))?;
        if !self.is_healthy() {
            return Err(object_unavailable(
                crate::cause::BackendFailure::CatalogClosed,
            ));
        }
        uploads.active += 1;
        Ok(UploadGuard {
            slot: super::super::UploadSlot::Counted {
                catalog: self.clone(),
                _task: task,
            },
            replay: None,
            _activity: activity,
        })
    }

    pub(crate) async fn put_object_prechecked(
        &self,
        upload: ObjectUpload<'_>,
        body: mpsc::Receiver<Result<UploadChunk, io::Error>>,
        permit: UploadGuard,
    ) -> Result<ObjectRecord, ObjectError> {
        self.put_object_with_mode(
            upload,
            body,
            permit,
            super::super::admin::PublishMode::Replace,
            PublishIdentity::Assigned,
            OwnerAssignment::Request,
        )
        .await
    }

    pub(in crate::storage::catalog) async fn put_object_with_mode(
        &self,
        upload: ObjectUpload<'_>,
        body: mpsc::Receiver<Result<UploadChunk, io::Error>>,
        mut permit: UploadGuard,
        mode: super::super::admin::PublishMode,
        identity: PublishIdentity,
        owner: OwnerAssignment,
    ) -> Result<ObjectRecord, ObjectError> {
        let ObjectUpload {
            key,
            content_type,
            expected,
            conditions,
            max_bytes,
            metadata,
            access,
        } = upload;
        let (bucket, name) = key.parts();
        crate::object::validate_fixed_metadata("contentType", &content_type)?;
        metadata.validate()?;
        let catalog = self.clone();
        let bucket = bucket.to_owned();
        let name = name.to_owned();
        let (_request, cancellation) = oneshot::channel::<()>();
        // A replayable upload carries the hashing context its fingerprint needs from the start.
        let mut replay = permit
            .replay
            .take()
            .map(|replay| (replay, ring::digest::Context::new(&ring::digest::SHA256)));
        // Cancellation must not release directory ownership during publication or cleanup.
        crate::task::spawn_supervised("object-upload", async move {
            let permit = Arc::new(permit);
            let blob =
                super::super::super::blob_id::BlobId::generate().map_err(object_unavailable)?;
            let id = blob;
            let stage = blob.staging_path(&catalog.0.storage.data_dir);
            let published = blob.blob_path(&catalog.0.storage.data_dir);
            let mut file = catalog.0.storage.backend.stage(&id, permit.clone()).await?;
            let result = async {
                let uploaded = write_stream(
                    &mut file,
                    expected,
                    max_bytes,
                    body,
                    cancellation,
                    &catalog,
                    replay.as_mut().map(|(_, sha256)| sha256),
                )
                .await?;
                match file {
                    UploadSink::Memory(memory) => memory.publish(id.to_hex())?,
                    UploadSink::Disk(file) => {
                        drop(file);
                        catalog
                            .publish_staged(stage.clone(), published.clone())
                            .await?;
                    }
                }
                let commit = UploadCommit {
                    backend: catalog.0.storage.backend.kind(),
                    bucket,
                    name,
                    content_type,
                    metadata,
                    conditions,
                    access,
                    principals: catalog.0.policy.principals.clone(),
                    mode,
                    identity,
                    owner,
                    replay: replay
                        .map(|(replay, sha256)| ReplayedUpload::new(replay, sha256))
                        .transpose()?,
                    clock: catalog.0.policy.clock.clone(),
                    blob_id: id,
                    body: uploaded,
                };
                catalog.commit_upload(commit).await
            }
            .await;
            match &result {
                Ok(CommitOutcome::Published {
                    retired, journaled, ..
                }) => {
                    catalog.schedule_expiry(*retired);
                    catalog.reclaim_if(*journaled).await
                }
                Ok(CommitOutcome::Replayed(_) | CommitOutcome::Unchanged(_)) | Err(_) => {
                    catalog
                        .discard_staged(StagedBlob {
                            id,
                            stage: (!catalog.0.storage.backend.is_memory()).then_some(stage),
                        })
                        .await;
                }
            }
            result.map(CommitOutcome::into_record)
        })
        .await?
    }
}

pub(in crate::storage::catalog) enum UploadSink {
    Disk(StagedFile),
    Memory(super::super::super::memory::Stage),
}

/// Streams the body into `file`, also feeding `sha256` when the caller needs that digest.
pub(in crate::storage::catalog) async fn write_stream(
    file: &mut UploadSink,
    mut expected: ExpectedHashes,
    max_bytes: u64,
    mut body: mpsc::Receiver<Result<UploadChunk, io::Error>>,
    mut cancellation: oneshot::Receiver<()>,
    catalog: &Catalog,
    mut sha256: Option<&mut ring::digest::Context>,
) -> Result<UploadedBody, ObjectError> {
    let mut size = 0_u64;
    let mut hasher = Hasher::default();
    let closing = catalog.0.shutdown.token.cancelled();
    tokio::pin!(closing);
    let received = async {
        loop {
            if catalog.is_closing() {
                return Err(object_unavailable("catalog is closing"));
            }
            let chunk = tokio::select! {
                biased;
                _ = &mut closing => return Err(object_unavailable("catalog is closing")),
                _ = &mut cancellation => {
                    return Err(ObjectError::BodyAborted("upload cancelled".into()));
                }
                chunk = body.recv() => chunk,
            };
            let chunk = chunk
                .ok_or_else(|| ObjectError::BodyAborted("missing body EOF".into()))?
                .map_err(|error| {
                    if error.kind() == io::ErrorKind::StorageFull {
                        ObjectError::Io(error.into())
                    } else {
                        ObjectError::body_aborted(error)
                    }
                })?;
            let chunk = match chunk {
                UploadChunk::End => break,
                UploadChunk::EndWithHashes(hashes) => {
                    expected = expected
                        .merge(hashes)
                        .map_err(|ChecksumConflict(_)| ObjectError::ChecksumMismatch)?;
                    break;
                }
                UploadChunk::Data(chunk) => chunk,
            };
            size = size
                .checked_add(chunk.len() as u64)
                .filter(|size| *size <= max_bytes)
                .ok_or(ObjectError::TooLarge)?;
            for part in chunk.chunks(CHUNK_SIZE) {
                hasher.update(part);
                if let Some(sha256) = sha256.as_deref_mut() {
                    sha256.update(part);
                }
                match file {
                    UploadSink::Disk(staged) => staged.write(part).await?,
                    UploadSink::Memory(stage) => stage.write(part)?,
                }
            }
        }
        Ok::<_, ObjectError>(expected)
    }
    .await;
    let expected = match file {
        UploadSink::Disk(staged) => staged.settle_result(received).await?,
        UploadSink::Memory(_) => received?,
    };
    let hashes = hasher.finish();
    expected.verify(&hashes)?;
    let Hashes { md5, crc32c } = hashes;
    if let UploadSink::Disk(staged) = file {
        staged.make_durable().await?;
    }
    Ok(UploadedBody { size, md5, crc32c })
}
