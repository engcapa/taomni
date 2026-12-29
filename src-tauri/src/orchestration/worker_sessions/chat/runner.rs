//! The CPU decoder still receives only the approved prompt after an
//! isolated child has been verified. Never use the browser mode here.
use super::super::{Resource, companion};
use super::{Answer, Failure, Review};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

pub(super) async fn run(
    review: Arc<Review>,
    stop: CancellationToken,
) -> std::result::Result<Answer, Failure> {
    let Resource::Chat(input) = &review.resource else {
        return Err(Failure::Revoked);
    };
    companion::prepare(review.clone(), stop.clone()).await?;
    let request = input.request(&review.token).map_err(|_| Failure::Failed)?;
    let output = companion::exchange(&review, stop, request).await?;
    Answer::parse(&output, &review.token, input.image.id(), input.vault)
        .map_err(|_| Failure::Failed)
}

#[cfg(test)]
use {
    super::super::companion::{command, started},
    std::path::Path,
};

#[test]
fn r366_launch_only_maps_runtime_libraries_and_pinned_files_without_a_host_network() {
    let cmd = command(
        Path::new("/usr/bin/bwrap"),
        Path::new("/bundle/cli"),
        Some(Path::new("/data/selected.gguf")),
        8,
    );
    let args = cmd
        .as_std()
        .get_args()
        .map(|a| a.to_str().unwrap())
        .collect::<Vec<_>>();
    assert!(args.ends_with(&["--", "/inference/decoder", "--taomni-local-chat-v1"]));
    for absent in [
        "/usr",
        "/usr/bin",
        "/etc/hosts",
        "/home",
        "/bin",
        "--share-net",
        "--bind",
    ] {
        assert!(!args.contains(&absent));
    }
    for flag in [
        "--json-status-fd",
        "--disable-userns",
        "--unshare-all",
        "--die-with-parent",
        "--clearenv",
        "--new-session",
    ] {
        assert!(args.contains(&flag));
    }
    assert!(args.windows(3).any(|v| v
        == [
            "--ro-bind",
            "/data/selected.gguf",
            "/inference/weights.gguf"
        ]));
    assert!(started(b"{\"child-pid\":42}\n"));
    for malformed in [
        "{}",
        "{\"child-pid\":1}\n",
        "{\"child-pid\":2,\"exit-code\":0}\n",
    ] {
        assert!(!started(malformed.as_bytes()));
    }
}
