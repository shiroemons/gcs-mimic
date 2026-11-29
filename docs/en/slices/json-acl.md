# JSON access control lists

<!-- markdownlint-configure-file {"MD013": false} -->

Scope: JSON-BUCKETACCESSCONTROLS-001..006, JSON-DEFAULTOBJECTACCESSCONTROLS-001..006,
JSON-OBJECTACCESSCONTROLS-001..006, the ACL part of BEHAVIOR-COMMON-005,
DESIGN-018 and DESIGN-020. Contract checked on 2026-10-29; the feature ledger
owns status. Every broad row stays PARTIAL. This checkpoint covers stored,
rendered and managed ACLs; subsequent selected-generation object read grants
and remaining permission work are recorded in [ACL permission effects](acl-permission-effects.md).

## Acceptance contract

- `GET|POST b/{bucket}/acl`, `GET|PATCH|PUT|DELETE b/{bucket}/acl/{entity}` and the
  same shapes under `defaultObjectAcl` and `o/{object}/acl` list, get, insert,
  patch, update and delete one entity. Object routes accept `generation`; the
  default object ACL list accepts bucket `ifMetagenerationMatch` (412) and
  `ifMetagenerationNotMatch` (304).
- A bucket, default object ACL or object generation without stored entries has
  the `projectPrivate` canned ACL of the owning project:
  `project-owners-N OWNER`, `project-editors-N OWNER`, `project-viewers-N READER`.
  `N` is the bucket's local project number: a numeric local project ID, or a
  number derived from any other ID ([project numbers](project-numbers.md)).
  The native profile renders the same number as `projectNumber`. The
  fake-gcs-server profile fixes `projectNumber` at `"0"`, so its ACL entries and
  `owner` name the local project number instead.
- Entities follow the pinned Discovery forms: `user-`/`group-` email or ID,
  `domain-`, `project-{owners,editors,viewers}-ID`, `allUsers`,
  `allAuthenticatedUsers`. Roles are `OWNER`, `WRITER`, `READER` for bucket ACLs
  and `OWNER`, `READER` for default object and object ACLs.
- Insert, update and patch upsert the entity: Go `ACL().Set` sends update for a
  new entity and Ruby `add_reader` sends insert. Patch without `role` keeps an
  existing role and fails with 400 `required` for a new entity. A body entity
  that differs from the path entity fails with 400.
- Each change advances the containing bucket or object metageneration and
  `updated`, inside the same transaction, and journals the change. At most 100
  entries are stored per resource; the 101st new entity fails with 400 `invalid`.
- Resources use the Discovery fields: `kind`, `entity`, `role`, `etag` and the
  derived `email`, `entityId`, `domain` or `projectTeam`. Bucket entries add
  `id` (`bucket/entity`), `selfLink` and `bucket`. Object entries add `id`
  (`bucket/object/generation/entity`), `selfLink`, `bucket`, `object` and
  `generation`. Default object entries describe future objects and name no
  resource. `etag` encodes generation (objects) and metageneration as the
  service's protobuf-style base64, for example `CAE=` for metageneration 1.
- New object generations copy a stored default object ACL in the publishing
  transaction (media, multipart, resumable, copy, compose, rewrite, move,
  restore, XML PUT and administrative publication). Later default changes never
  rewrite existing objects; a replacement generation receives the current
  default, not the replaced object's ACL. ACL rows are deleted with their bucket
  or object generation.
- `projection=full` adds bucket `acl`,
  `defaultObjectAcl` and `owner` (`project-owners-N`) and object `acl` to bucket
  get/list/insert/patch/update/restore and object get/list/insert/patch/update/copy/
  move responses, resumable-upload completions and rewrite results; object
  compose and restore answer without ACL fields, as observed on the wire. A
  resumable session stores its completed resource without ACL fields or field
  selection: the completing request, a later status or retry request and a
  refused cancellation each add the object's `acl` and `owner` as they are then,
  and apply the initiation's `fields` afterwards. These are the answers of the
  JSON session URI: the XML session URI answers from the stored resource without
  the initiation's `projection` and `fields`, because XML reports the object
  through headers that no JSON response option shapes (owner decision of
  2026-11-29). Requests on the session URI carry no credentials of their own, so the initiator's stored access decides
  whether those answers may carry the ACL fields, as a strict caller's own
  permission does elsewhere: an anonymous initiator gets none. Cloud Storage answered the
  completing and the status request, and a full-projection rewrite, with those
  fields (recorded 2026-11-17, case `obj-full-projection-writes`); the Go SDK's
  Writer and Copier always ask for `full`. The refused cancellation follows by
  inference. An answer after an ACL change keeps the stored resource's
  metageneration, so its entry etags are those of that metageneration. A session
  completed before this behavior stored its resource after its field selection;
  when that selection dropped an identity field (`bucket`, `name`, `generation`,
  `metageneration`), its answers go without ACL fields. Without a `projection` parameter a native
  bucket PATCH defaults to `full`, and a native bucket PUT defaults to `noAcl`
  unless it carries `predefinedAcl` or `predefinedDefaultObjectAcl`, as recorded
  on 2026-10-31; the fake-gcs-server profile defaults a bucket PUT to `full` and
  a bucket PATCH to `noAcl`. Bucket insert and get default to `noAcl` in both
  profiles. Strict callers without
  `storage.buckets.getIamPolicy` or `storage.objects.getIamPolicy` receive the
  resource without ACL fields or bucket `owner`, in both profiles.
- Bucket PATCH/PUT `acl` and `defaultObjectAcl`, and object PATCH/PUT `acl`,
  replace the entire supplied array. An empty array clears the ACL; omission
  preserves it for both methods. Output-only fields on entries are ignored.
  Null, non-array input, invalid entities/roles, duplicate entities and arrays
  over 100 entries fail without mutation. Bucket roles include `WRITER`;
  default object and object roles do not.
- Resource ACL replacement requires both the metadata `update` permission and
  the resource's `setIamPolicy` permission. As an existing local accommodation,
  a caller without `setIamPolicy` but with `getIamPolicy` can echo the current
  entity/role set in any order; the comparison and metadata update share the
  transaction, and the ACL stays unchanged. Changed arrays still require `setIamPolicy`.
  An update-only caller receives the same 403 for unchanged and changed arrays;
  no comparison exposes the stored ACL. `getIamPolicy` still controls response
  projection independently.
- The object permission regression uses both PATCH and PUT: reordered identical
  ACL echoes succeed with update/getIamPolicy, changed ACLs return 403 without
  metadata changes, and update/setIamPolicy without getIamPolicy replaces the
  ACL while omitting it from the response. Test:
  `object_resource_acl_echo_and_replacement_keep_read_and_write_permissions_separate`.
- ACL arrays and other supplied metadata commit in one catalog transaction,
  with one metageneration increment and journal entry. Object generation and
  generation/metageneration conditions select and constrain that same update.
  Invalid metadata, permissions, preconditions, UBLA or PAP roll back all changes.
  A combined bucket policy/ACL update checks its resulting UBLA/PAP settings.
  PUT retains its existing metadata-map/content replacement behavior; ACL
  omission does not reset stored entries.
- With uniform bucket-level access enabled every ACL method returns 400 `invalid`
  and full projection omits `acl`, `defaultObjectAcl` and the bucket `owner` in
  both profiles, whatever the route or `fields` selection, as Cloud Storage does
  (recorded 2026-10-31); the pinned fake-gcs-server never returns them.
  Stored entries survive and reappear when uniform access is disabled.
- With public access prevention in effect, adding `allUsers` or
  `allAuthenticatedUsers` fails with 412 `conditionNotMet`, as IAM policy
  submissions do.
- Strict mode requires `storage.buckets.getIamPolicy`/`setIamPolicy` for bucket
  and default object ACLs and `storage.objects.getIamPolicy`/`setIamPolicy` for
  object ACLs; anonymous callers without a grant receive 401.
- Schema 33 adds `acl_bucket_entries` and `acl_object_entries`; existing buckets
  and objects keep the virtual `projectPrivate` ACL.

## Sources and local choices

- [Access control lists](https://docs.cloud.google.com/storage/docs/access-control/lists)
- [BucketAccessControls](https://docs.cloud.google.com/storage/docs/json_api/v1/bucketAccessControls),
  [DefaultObjectAccessControls](https://docs.cloud.google.com/storage/docs/json_api/v1/defaultObjectAccessControls)
  and [ObjectAccessControls](https://docs.cloud.google.com/storage/docs/json_api/v1/objectAccessControls)
- [Uniform bucket-level access](https://docs.cloud.google.com/storage/docs/uniform-bucket-level-access)
- [Public access prevention](https://docs.cloud.google.com/storage/docs/public-access-prevention)
- [Bucket PATCH](https://docs.cloud.google.com/storage/docs/json_api/v1/buckets/patch),
  [Object PATCH](https://docs.cloud.google.com/storage/docs/json_api/v1/objects/patch)
  and [JSON PATCH semantics](https://docs.cloud.google.com/storage/docs/json_api#patch)
  (checked 2026-10-29): arrays replace, metadata update and ACL set permissions
  are both required, and ACL read permission governs the response.
- Pinned Discovery schemas and methods in `compatibility/upstream/json-schemas.json`
  and `compatibility/upstream/json-methods.json` (revision `20261020`).

Local choices without provider evidence: upsert semantics of insert/update/patch
for a new entity (derived from Go and Ruby SDK usage), error reasons and
messages for uniform access, missing entities and the entry limit, the project
number `0` for non-numeric local project IDs, accepting any syntactically valid
email without account lookup and keeping entity case as sent, omitting
`id`/`selfLink` from default object entries, omitting ACL fields instead of
failing when a strict caller lacks ACL read permission, rejecting duplicate
entities, and null ACL rejection. Resource ACL replacements use 400
`invalidArgument` under UBLA (fake-gcs-server profile: `invalid`); dedicated ACL
routes retain 400 `invalid`. Exact mixed-error precedence is unverified.

## Limitations

- The original storage checkpoint did not evaluate ACL grants. Selected-generation
  object READER/OWNER reads now have [permission evidence](acl-permission-effects.md);
  bucket, owner, membership and canned/default ACL work remains scoped separately.
- The creator is modeled only for the native permissive profile: objects written
  without authentication carry the configured local creator (`local_creator_email`,
  default `local-user@gcs-mimic.invalid`) as `owner` and as the last default ACL
  `user-` OWNER entry (project teams first, as recorded). The creator never
  authorizes anything. Strict objects carry the registered caller; the legacy
  profile keeps `project-owners-N`. The position of the creator entry after
  entries are deleted and re-added is not remembered (it is always last).
- Upload `predefinedAcl` (media, multipart, resumable) is applied as recorded in
  [upload predefined ACL evidence](../evidence/upload-predefined-acl.md), and
  copy, rewrite and compose apply `destinationPredefinedAcl` the same way.
  Object PATCH/PUT `predefinedAcl` replaces the stored ACL through the same
  path as an `acl` body, which it cannot accompany. Bucket insert
  `predefinedAcl`/`predefinedDefaultObjectAcl` keep their existing responses
  (DESIGN-019); `acl` in insert/copy/rewrite bodies remains unsupported.
- Restore does not offer `copySourceAcl` and uses the default object ACL, and
  move keeps the source's ACL as its contract states, which `projection=full`
  on a move renders.
- `userProject` is ignored, as on every JSON method (SPEC-SDK-UNSUPPORTED).
