use super::*;
fn device(key: &DeviceKey) -> Device {
    Device {
        id: Uuid::new_v4(),
        key: key.public.clone(),
        name: "Synthetic laptop".into(),
        platform: "linux".into(),
    }
}
#[test]
fn exact_recovery_control_chain_and_rejection() {
    let device = device(&DeviceKey::generate().unwrap());
    let original = Recovery::generate().unwrap();
    let copy = Recovery::parse(&original.code()).unwrap();
    assert_eq!(original.id, copy.id);
    let dir = Directory::create(device).unwrap();
    let first = dir.publish("scope-A", &original, None).unwrap();
    let bytes = encode(&first).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("Synthetic"));
    let open = |context: &str, code: &Recovery, candidate: &[u8]| {
        Directory::open(context, code, &first.commit, candidate)
    };
    open("scope-A", &copy, &first.candidate).unwrap();
    assert!(open("scope-B", &copy, &first.candidate).is_err());
    assert!(open("scope-A", &Recovery::generate().unwrap(), &first.candidate).is_err());
    assert!(open("scope-A", &copy, &first.candidate[1..]).is_err());
    assert!(Recovery::parse("TS1-invalid").is_err());
    let next = dir.publish("scope-A", &copy, Some(&first.commit)).unwrap();
    next.commit
        .extends(1, &first.commit.hash().unwrap())
        .unwrap();
    assert!(
        first
            .commit
            .extends(2, &next.commit.hash().unwrap())
            .is_err()
    );
    let sibling = dir.publish("scope-A", &copy, Some(&first.commit)).unwrap();
    assert!(
        next.commit
            .extends(2, &sibling.commit.hash().unwrap())
            .is_err()
    );
    let mut damaged = next.commit;
    damaged.generation += 1;
    assert!(damaged.verify("scope-A").is_err());
}
#[test]
fn noise_request_approval_binding_and_deadline() {
    let a = DeviceKey::generate().unwrap();
    let b = DeviceKey::generate().unwrap();
    let temp = DeviceKey::generate().unwrap();
    let stranger = DeviceKey::generate().unwrap();
    let request = Route {
        kind: "request".into(),
        request: Uuid::new_v4(),
        receiver: Uuid::new_v4(),
        sender: Uuid::new_v4(),
        created: 10,
        expires: 600010,
        generation: 1,
        context: "scope".into(),
    };
    let message = Message {
        device: device(&b),
        check: String::new(),
        state: "request".into(),
        credential: None,
    };
    let (frame, check) = temp.send(&request, &a.public, &message).unwrap();
    let (_, expected, peer) = a.read(&frame, &request, None).unwrap();
    assert!(check == expected && peer == temp.public);
    assert!(stranger.read(&frame, &request, None).is_err());
    assert!(request.validate("scope", 1, 600010).is_err());
    assert!(request.validate("elsewhere", 1, 20).is_err());
    assert!(request.validate("scope", 2, 20).is_err());
    request.validate("scope", 1, 20).unwrap();
    let reply = request.next("decision", true);
    let response = Message {
        device: device(&a),
        check,
        state: "approved".into(),
        credential: Some("synthetic".into()),
    };
    let (answer, _) = a.send(&reply, &peer, &response).unwrap();
    let (contents, _, _) = temp.read(&answer, &reply, Some(&a.public)).unwrap();
    assert!(contents.credential.as_deref() == Some("synthetic"));
    assert!(stranger.read(&answer, &reply, Some(&a.public)).is_err());
    assert!(temp.read(&answer, &reply, Some(&stranger.public)).is_err());
    let mut other = answer.clone();
    other.route.request = Uuid::new_v4();
    assert!(temp.read(&other, &other.route, Some(&a.public)).is_err());
}
