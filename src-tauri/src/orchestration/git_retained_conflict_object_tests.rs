use super::*;
use flate2::{Compression, write::ZlibEncoder};
use std::io::Write;

fn encoded(raw: &[u8]) -> Vec<u8> {
    let mut zip = ZlibEncoder::new(Vec::new(), Compression::fast());
    zip.write_all(raw).unwrap();
    zip.finish().unwrap()
}

fn canonical(kind: Kind, content: &[u8]) -> (Vec<u8>, tree::Oid) {
    let mut raw = format!("{} {}\0", kind.name(), content.len()).into_bytes();
    raw.extend_from_slice(content);
    (encoded(&raw), Sha1::digest(&raw).into())
}

#[test]
fn r866_loose_stage_validation_rejects_different_objects_trailing_streams_and_decompression_excess()
{
    for size in [0, 1, DECODED, DECODED + 1] {
        let (file, id) = canonical(Kind::Blob, &vec![b'a'; size]);
        assert_eq!(
            verify_bytes(&file, Kind::Blob, &id).is_ok(),
            size <= DECODED
        );
        assert!(verify_bytes(&file, Kind::Tree, &id).is_err());
        assert!(verify_bytes(&file, Kind::Blob, &[1; 20]).is_err());
        assert!(verify_bytes(&file[..file.len() - 1], Kind::Blob, &id).is_err());
        let mut extra = file.clone();
        extra.extend_from_slice(&file);
        assert!(verify_bytes(&extra, Kind::Blob, &id).is_err());
    }
    for bad in [&b"blob 00\0"[..], b"blob 2\0x", b"missing", b"BlOb 0\0"] {
        assert!(verify_bytes(&encoded(bad), Kind::Blob, &Sha1::digest(bad).into()).is_err());
    }
}

#[test]
fn r866_merge_marker_objects_must_have_their_exact_commit_and_tree_shape() {
    let mut ordinary = b"100644 guide.txt\0".to_vec();
    ordinary.extend_from_slice(&[1; 20]);
    let (file, id) = canonical(Kind::Tree, &ordinary);
    verify_bytes(&file, Kind::Tree, &id).unwrap();
    let commit = format!(
        "tree {}\nauthor A <a@invalid> 0 +0000\ncommitter A <a@invalid> 0 +0000\n\nfixture",
        hex::encode(id)
    );
    let (commit, key) = canonical(Kind::Commit, commit.as_bytes());
    verify_bytes(&commit, Kind::Commit, &key).unwrap();
    assert!(verify_bytes(&commit, Kind::Tree, &key).is_err());
    for bad in [
        b"tree wrong\n\n".to_vec(),
        b"100644 file\0".to_vec(),
        [ordinary.clone(), ordinary].concat(),
    ] {
        for kind in [Kind::Tree, Kind::Commit] {
            let (file, key) = canonical(kind, &bad);
            assert!(verify_bytes(&file, kind, &key).is_err());
        }
    }
}
