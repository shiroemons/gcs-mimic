//! Entity tags of buckets, objects, ACL entries and IAM policies. Cloud Storage gives a
//! resource the same tag over the JSON API and gRPC, and the XML API quotes it for objects
//! without an MD5, so every adapter derives tags here.

use crate::{
    bucket::BucketRecord,
    object::{Generation, ObjectRecord},
};

/// The validator of one object generation. It carries no content hash, so a keyless metadata
/// read of an encrypted object learns nothing about its plaintext.
pub(crate) fn object_etag(object: &ObjectRecord) -> String {
    revision_etag(Some(object.generation), object.metageneration.get())
}

/// Cloud Storage encodes only the metageneration, so by inference from the encoding a recreated
/// bucket repeats its etag; that repetition itself has not been observed.
pub(crate) fn bucket_etag(bucket: &BucketRecord) -> String {
    revision_etag(None, bucket.metageneration)
}

/// The unquoted base64 protobuf message Cloud Storage uses as an ETag: the generation as
/// field 1 (objects only) and the metageneration as field 2 (field 1 for buckets). Recorded
/// responses carry the same value in the `ETag` header and the resource `etag` field. ACL
/// entries, buckets, objects and gRPC messages all share this encoding. The metageneration is a
/// plain `i64` because a bucket's may be zero or negative in an older catalog, and the varint
/// encodes it as its two's complement.
pub(crate) fn revision_etag(generation: Option<Generation>, metageneration: i64) -> String {
    /// Two tags and two varints of at most ten bytes each.
    const MAX_LEN: usize = 22;

    /// A message under construction in a stack array, so a tag costs no intermediate heap.
    struct Message {
        bytes: [u8; MAX_LEN],
        len: usize,
    }

    impl Message {
        #[expect(
            clippy::indexing_slicing,
            reason = "the two tags and two varints never exceed MAX_LEN"
        )]
        fn push(&mut self, byte: u8) {
            self.bytes[self.len] = byte;
            self.len += 1;
        }

        fn varint(&mut self, mut value: u64) {
            while value >= 0x80 {
                let [byte, ..] = value.to_le_bytes();
                self.push(byte | 0x80);
                value >>= 7;
            }
            let [byte, ..] = value.to_le_bytes();
            self.push(byte);
        }

        fn as_slice(&self) -> &[u8] {
            self.bytes.get(..self.len).unwrap_or_default()
        }
    }

    let mut message = Message {
        bytes: [0; MAX_LEN],
        len: 0,
    };
    message.push(0x08);
    if let Some(generation) = generation {
        message.varint(generation.get().cast_unsigned());
        message.push(0x10);
    }
    message.varint(metageneration.cast_unsigned());
    crate::base64::encode(message.as_slice())
}

/// The tag of an IAM policy: the base64 of its big-endian update sequence.
pub(crate) fn policy_etag(sequence: i64) -> String {
    crate::base64::encode(&sequence.to_be_bytes())
}
