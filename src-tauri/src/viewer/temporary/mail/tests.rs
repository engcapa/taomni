use super::*;
use crate::viewer::{
    self, is_owned_temp,
    local_html::{
        owner::{Owner, Selection},
        resource::{PreviewResourceRoot, verify_entry},
        service::Registry,
        validate_entry,
    },
    release_temp, retain_temp_viewer,
};
use std::fs;

const BODY: &[u8] = b"<p>read-only mail attachment</p>";

fn reserved() -> std::path::PathBuf {
    MailDelivery::reserve("message.HTM").unwrap().path.into()
}

fn delivered() -> std::path::PathBuf {
    let path = reserved();
    let delivery = MailDelivery::begin(&path).unwrap().unwrap();
    fs::write(&path, BODY).unwrap();
    delivery.finish(&path, BODY.len()).unwrap();
    path
}

#[test]
fn only_the_registered_destination_accepts_one_native_delivery() {
    let path = reserved();
    let name = path.to_str().unwrap();
    assert!(MailDelivery::reserve("note.txt").is_err());
    assert!(MailDelivery::reserve("../other.htm").is_err());
    assert!(validate_entry(name, LocalSource::MailAttachment).is_err());
    assert!(validate_entry(name, LocalSource::RemoteTemp).is_err());
    assert!(retain_temp_viewer(&path).is_err());
    let delivery = MailDelivery::begin(&path).unwrap().unwrap();
    assert!(MailDelivery::begin(&path).is_err());
    fs::write(&path, BODY).unwrap();
    assert!(validate_entry(name, LocalSource::MailAttachment).is_err());
    assert!(retain_temp_viewer(&path).is_err());
    delivery.finish(&path, BODY.len()).unwrap();
    let object = validate_entry(name, LocalSource::MailAttachment).unwrap();
    assert!(delivered_attachment(
        &object.canonical_path,
        &object.identity
    ));
    assert!(MailDelivery::begin(&path).is_err());
    for wrong in [
        LocalSource::Local,
        LocalSource::Workspace,
        LocalSource::RemoteTemp,
    ] {
        assert!(validate_entry(name, wrong).is_err());
    }
    release_temp(name).unwrap();
    assert!(!delivered_attachment(
        &object.canonical_path,
        &object.identity
    ));
    assert!(!path.exists());
}

#[test]
fn ordinary_saves_and_other_temp_sources_keep_their_own_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let user_file = dir.path().join("saved.html");
    fs::write(&user_file, BODY).unwrap();
    assert!(MailDelivery::begin(&user_file).unwrap().is_none());
    assert_eq!(fs::read(&user_file).unwrap(), BODY);
    let other = viewer::create_temp("remote.html", BODY).unwrap();
    let path = Path::new(&other.path);
    assert!(MailDelivery::begin(path).is_err());
    let object = validate_entry(&other.path, LocalSource::RemoteTemp).unwrap();
    assert!(!delivered_attachment(
        &object.canonical_path,
        &object.identity
    ));
    assert_eq!(fs::read(path).unwrap(), BODY);
    release_temp(&other.path).unwrap();
    let text = viewer::create_temp("note.txt", b"text").unwrap();
    assert!(
        MailDelivery::begin(Path::new(&text.path))
            .unwrap()
            .is_none()
    );
    assert_eq!(fs::read(&text.path).unwrap(), b"text");
    release_temp(&text.path).unwrap();
}

#[test]
fn cancelled_failed_and_redirected_downloads_retire_only_the_original_reservation() {
    let another = delivered();
    for fault in ["cancel", "path", "size", "revoked"] {
        let path = reserved();
        let delivery = MailDelivery::begin(&path).unwrap().unwrap();
        fs::write(&path, BODY).unwrap();
        match fault {
            "cancel" => drop(delivery),
            "path" => assert!(delivery.finish(&another, BODY.len()).is_err()),
            "size" => assert!(delivery.finish(&path, BODY.len() + 1).is_err()),
            "revoked" => {
                release_temp(path.to_str().unwrap()).unwrap();
                assert!(!is_owned_temp(&path));
                assert!(delivery.finish(&path, BODY.len()).is_err());
            }
            _ => unreachable!(),
        }
        assert!(!is_owned_temp(&path));
        assert!(!path.parent().unwrap().exists());
        assert_eq!(fs::read(&another).unwrap(), BODY);
    }
    release_temp(another.to_str().unwrap()).unwrap();
}

#[test]
fn a_replaced_attachment_cannot_be_reread_even_on_an_explicit_reload() {
    let path = delivered();
    let name = path.to_str().unwrap();
    let object = validate_entry(name, LocalSource::MailAttachment).unwrap();
    let root: PreviewResourceRoot<()> = PreviewResourceRoot::SingleFile {
        path: object.canonical_path.clone(),
        name: object.name.clone(),
    };
    assert_eq!(
        verify_entry(&root, &object.name, None).unwrap(),
        object.identity
    );
    let replacement = path.with_file_name("fresh");
    fs::write(&replacement, BODY).unwrap();
    fs::rename(&path, path.with_file_name("previous")).unwrap();
    fs::rename(&replacement, &path).unwrap();
    assert!(validate_entry(name, LocalSource::MailAttachment).is_err());
    assert!(verify_entry(&root, &object.name, None).is_err());
    release_temp(name).unwrap();
}

#[test]
fn delivery_alone_does_not_authorize_a_core_preview() {
    let path = delivered();
    let name = path.to_str().unwrap();
    let registry = Arc::new(Registry::default());
    let owner = Owner::new(&registry, "profile");
    let main = owner.attach("main").unwrap();
    let request = |source| Selection {
        path: name,
        request_id: "new",
        read_only_reason: Some("attachment"),
        source,
    };
    assert!(
        owner
            .grant(&main, request(LocalSource::RemoteTemp))
            .is_err()
    );
    assert!(
        owner
            .grant(&main, request(LocalSource::MailAttachment))
            .is_err()
    );
    // The caller cannot present a fingerprint to the ordinary grant path.
    // Even a matching one in renderer-controlled metadata conveys no authority.
    let real = validate_entry(name, LocalSource::MailAttachment)
        .unwrap()
        .module_fingerprint();
    for supplied in ["unreviewed", real.as_str()] {
        assert!(
            owner
                .grant(
                    &main,
                    Selection {
                        request_id: supplied,
                        read_only_reason: Some(supplied),
                        ..request(LocalSource::MailAttachment)
                    }
                )
                .is_err()
        );
    }
    assert!(owner.snapshot(&main).unwrap().is_empty());
    release_temp(name).unwrap();
}
