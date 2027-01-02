use super::*;

#[test]
fn only_the_renderer_of_a_verified_warp_session_can_use_software_compositing() {
    let root = Path::new("unused");
    const HINT: &str = "--disable-gpu-compositing";
    let renderer = vec!["--type=renderer".to_owned(), HINT.to_owned()];
    assert!(role(&renderer, root, false).is_err());
    assert_eq!(role(&renderer, root, true).unwrap(), b'r');
    assert!(diagnostic_role(renderer.clone(), root, true).is_err());
    let mut diagnostic = renderer.clone();
    diagnostic.push("--no-sandbox".into());
    assert!(role(&diagnostic, root, true).is_err());
    assert!(diagnostic_role(diagnostic.clone(), root, false).is_err());
    assert_eq!(diagnostic_role(diagnostic, root, true).unwrap(), b'r');

    for invalid in [
        "--disable-gpu-compositing=",
        "--disable-gpu-compositing=0",
        "--disable-gpu-compositing-extra",
        "--Disable-Gpu-Compositing",
        "-disable-gpu-compositing",
        "/disable-gpu-compositing",
    ] {
        let mut changed = renderer.clone();
        changed[1] = invalid.into();
        assert!(role(&changed, root, true).is_err(), "{invalid}");
    }
    for forbidden in [
        HINT,
        "--type=renderer",
        "--type=gpu-process",
        "--disable-gpu",
        "--disable-gpu-sandbox",
        "--disable-d3d11-warp",
        "--disable-software-rasterizer",
        "--use-angle=d3d11",
        "--use-angle=d3d11-warp-webgl",
        "--use-angle=swiftshader",
        "--use-gl=angle",
        "--enable-unsafe-swiftshader",
        "--ignore-gpu-blocklist",
        "--disable-web-security",
        "--no-sandbox",
    ] {
        let mut changed = renderer.clone();
        changed.push(forbidden.into());
        assert!(role(&changed, root, true).is_err(), "{forbidden}");
    }
    for (service, sandbox) in [
        ("network.mojom.NetworkService", "network"),
        ("storage.mojom.StorageService", "service"),
        ("audio.mojom.AudioService", "audio"),
        ("video_capture.mojom.VideoCaptureService", "video_capture"),
    ] {
        let args = vec![
            "--type=utility".into(),
            format!("--utility-sub-type={service}"),
            format!("--service-sandbox-type={sandbox}"),
            HINT.into(),
        ];
        assert!(role(&args, root, true).is_err(), "{service}");
    }
    for backend in ["d3d11", "d3d11-warp-webgl"] {
        let args = vec![
            "--type=gpu-process".into(),
            "--use-gl=angle".into(),
            format!("--use-angle={backend}"),
            HINT.into(),
        ];
        assert!(role(&args, root, true).is_err(), "{backend}");
    }
}

#[test]
fn ordinary_and_diagnostic_role_receipts_are_mutually_exclusive() {
    let root = Path::new("unused");
    let ordinary = vec!["--type=renderer".to_owned()];
    assert_eq!(role(&ordinary, root, false).unwrap(), b'r');
    assert!(diagnostic_role(ordinary.clone(), root, false).is_err());
    let mut diagnostic = ordinary;
    diagnostic.push("--no-sandbox".to_owned());
    assert!(role(&diagnostic, root, false).is_err());
    assert_eq!(
        diagnostic_role(diagnostic.clone(), root, false).unwrap(),
        b'r'
    );
    for invalid in [
        "--no-sandbox",
        "--no-sandbox=false",
        "--disable-web-security",
        "--ignore-certificate-errors",
        "--remote-debugging-pipe",
        "--remote-debugging-port=9222",
        "--use-fake-device-for-media-stream",
        "--disable-gpu-sandbox",
        "--type=utility",
    ] {
        let mut failed = diagnostic.clone();
        failed.push(invalid.to_owned());
        assert!(diagnostic_role(failed, root, false).is_err(), "{invalid}");
    }
    for (service, sandbox) in [
        ("audio.mojom.AudioService", "audio"),
        ("video_capture.mojom.VideoCaptureService", "video_capture"),
    ] {
        let args = vec![
            "--type=utility".into(),
            format!("--utility-sub-type={service}"),
            format!("--service-sandbox-type={sandbox}"),
            "--no-sandbox".into(),
        ];
        assert!(diagnostic_role(args, root, false).is_err());
    }
}

#[test]
fn require_unique_hardware_and_network_roles() {
    let startup = Path::new("unused");
    let mut flags = vec![
        "--type=gpu-process".into(),
        "--use-angle=d3d11".into(),
        "--use-gl=angle".into(),
    ];
    assert_eq!(role(&flags, startup, false).unwrap(), b'g');
    let mut software = flags.clone();
    software[1] = "--use-angle=d3d11-warp-webgl".into();
    assert_eq!(role(&software, startup, false).unwrap(), b'g');
    for blocked in ["--disable-d3d11-warp", "--disable-software-rasterizer"] {
        software.push(blocked.into());
        assert!(role(&software, startup, false).is_err());
        software.pop();
    }
    software.push("--no-sandbox".into());
    assert_eq!(
        diagnostic_role(software.clone(), startup, false).unwrap(),
        b'g'
    );
    assert!(role(&software, startup, false).is_err());
    for backend in ["d3d11-warp", "warp", "swiftshader-webgl", "d3d11on12", ""] {
        software[1] = format!("--use-angle={backend}");
        assert!(diagnostic_role(software.clone(), startup, false).is_err());
    }
    for bad in [
        "--type=renderer",
        "--no-sandbox",
        "--use-angle=warp",
        "--ignore-certificate-errors",
    ] {
        flags.push(bad.to_owned());
        assert!(role(&flags, startup, false).is_err());
        flags.pop();
    }
    let mut slot = None;
    assert!(singleton(&mut slot, Some(130), 131).is_err());
    assert!(singleton(&mut None, Some(130), 130).is_ok());
}
