//! Frame construction and correlation only, with no bus or socket.
use super::*;
use ashpd::zbus::zvariant::OwnedValue;
const SENDER: &str = ":1.5";
const OWNER: &str = ":1.82";

fn call() -> Message {
    frame(SENDER, OWNER, StatusKind::Completed, Language::English).unwrap()
}

fn answer(request: &Message, owner: &'static str, id: u32) -> Message {
    Message::method_return(&request.header())
        .unwrap()
        .sender(owner)
        .unwrap()
        .build(&id)
        .unwrap()
}

#[test]
fn r1296_session_address_cannot_redirect_to_remote_private_or_mixed_transport() {
    assert!(configured(1000, None, None));
    assert!(configured(
        1000,
        Some("/run/user/1000"),
        Some("unix:path=/run/user/1000/bus")
    ));
    assert!(!configured(0, None, None));
    assert!(!configured(1000, Some("/tmp/user"), None));
    for override_address in [
        "",
        "unix:path=/run/user/1001/bus",
        "unix:path=/run/user/1000/./bus",
        "unix:abstract=bus",
        "tcp:host=localhost",
        "unix:path=/run/user/1000/bus;tcp:host=x",
        "autolaunch:",
        "unix:path=/run/user/1000/bus,guid=unexpected",
    ] {
        assert!(!configured(1000, None, Some(override_address)));
    }
}

#[test]
fn r1296_daemon_identity_pins_the_process_bus_and_each_socket_object() {
    let expected = fixture();
    assert!(unique(&expected.owner));
    for name in [
        "",
        ":1.",
        ":2.3",
        ":1.+2",
        ":1.00",
        ":1.03",
        "org.freedesktop.Notifications",
        ":1.4\n",
    ] {
        assert!(!unique(name));
        assert!(frame(SENDER, name, StatusKind::Failed, Language::Chinese).is_err());
    }
    assert!(frame(SENDER, SENDER, StatusKind::Failed, Language::Chinese).is_err());
    for i in 0..6 {
        let mut other = expected.clone();
        match i {
            0 => other.socket.uid += 1,
            1 => other.socket.runtime.1 += 1,
            2 => other.socket.socket.0 += 1,
            3 => other.owner.push('1'),
            4 => other.pid += 1,
            _ => other.guid.push('x'),
        }
        assert!(other != expected);
    }
}

#[test]
fn r1296_fixed_notice_has_no_activation_action_sound_icon_or_identifying_content() {
    type Payload = (
        String,
        u32,
        String,
        String,
        String,
        Vec<String>,
        HashMap<String, OwnedValue>,
        i32,
    );
    for (status, language, expected) in [
        (
            StatusKind::Completed,
            Language::English,
            "A task completed.",
        ),
        (StatusKind::Completed, Language::Chinese, "一项任务已完成。"),
        (StatusKind::Failed, Language::English, "A task failed."),
        (StatusKind::Failed, Language::Chinese, "一项任务失败。"),
    ] {
        let message = frame(SENDER, OWNER, status, language).unwrap();
        let header = message.header();
        assert!(
            message
                .primary_header()
                .flags()
                .contains(Flags::NoAutoStart)
        );
        assert_eq!(header.path().unwrap().as_str(), PATH);
        assert_eq!(header.member().unwrap().as_str(), "Notify");
        assert_eq!(header.destination().unwrap().as_str(), OWNER);
        assert_eq!(header.interface().unwrap().as_str(), DAEMON);
        assert_eq!(header.sender().unwrap().as_str(), SENDER);
        let (app, id, icon, title, body, actions, mut hints, timeout) =
            message.body().deserialize::<Payload>().unwrap();
        assert!(message.body().len() < 256);
        assert_eq!(app, "Taomni");
        assert_eq!(id, 0);
        assert_eq!(icon, "");
        assert_eq!(title, "Taomni");
        assert_eq!(body, expected);
        assert!(actions.is_empty());
        assert!(bool::try_from(hints.remove("suppress-sound").unwrap()).unwrap());
        assert!(bool::try_from(hints.remove("transient").unwrap()).unwrap());
        assert_eq!(u8::try_from(hints.remove("urgency").unwrap()).unwrap(), 0);
        assert!(hints.is_empty());
        assert_eq!(timeout, 5000);
    }
}

#[test]
fn r1296_only_the_exact_daemon_method_return_and_unsigned_id_confirm_acceptance() {
    let request = call();
    assert_eq!(
        outcome(&request, &answer(&request, OWNER, 7)),
        Outcome::Accepted
    );
    for message in [
        answer(&request, OWNER, 0),
        answer(&request, ":1.83", 7),
        answer(&request, BUS, 7),
        answer(&call(), OWNER, 7),
        Message::method_return(&request.header())
            .unwrap()
            .sender(OWNER)
            .unwrap()
            .build(&"7")
            .unwrap(),
        Message::method_return(&request.header())
            .unwrap()
            .sender(OWNER)
            .unwrap()
            .build(&7i32)
            .unwrap(),
        Message::method_return(&request.header())
            .unwrap()
            .sender(OWNER)
            .unwrap()
            .destination(":1.6")
            .unwrap()
            .build(&7u32)
            .unwrap(),
        Message::method_return(&request.header())
            .unwrap()
            .sender(OWNER)
            .unwrap()
            .build(&(7u32, 8u32))
            .unwrap(),
    ] {
        assert_eq!(outcome(&request, &message), Outcome::Uncertain);
    }
}

#[test]
fn r1296_reject_unverified_error_senders_and_never_treat_no_reply_as_a_refusal() {
    let request = call();
    for (origin, name, result) in [
        (
            BUS,
            "org.freedesktop.DBus.Error.AccessDenied",
            Outcome::NotAccepted,
        ),
        (
            OWNER,
            "org.freedesktop.DBus.Error.UnknownMethod",
            Outcome::NotAccepted,
        ),
        (
            BUS,
            "org.freedesktop.DBus.Error.NameHasNoOwner",
            Outcome::NotAccepted,
        ),
        (
            BUS,
            "org.freedesktop.DBus.Error.NoReply",
            Outcome::Uncertain,
        ),
        (
            OWNER,
            "org.freedesktop.DBus.Error.Timeout",
            Outcome::Uncertain,
        ),
        (
            OWNER,
            "org.freedesktop.DBus.Error.Failed",
            Outcome::Uncertain,
        ),
        (
            ":1.83",
            "org.freedesktop.DBus.Error.AccessDenied",
            Outcome::Uncertain,
        ),
    ] {
        let reply = Message::error(&request.header(), name)
            .unwrap()
            .sender(origin)
            .unwrap()
            .build(&"private-text")
            .unwrap();
        assert_eq!(outcome(&request, &reply), result);
    }
}
