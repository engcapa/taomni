//! Host ownership, local lab binding and the independent EGL sandbox contract.
use super::*;

#[test]
fn only_the_local_stock_comparison_can_match_an_unmapped_owner() {
    assert!(render_owner(0, || panic!("host root needs no QA proof")));
    assert!(!render_owner(1000, || panic!(
        "ordinary owners are untrusted"
    )));
    assert!(!render_owner(65534, String::new));
    let expected = option_env!("TAOMNI_LOCAL_DRM").unwrap_or_default();
    let local = cfg!(all(
        feature = "linux-stock-comparison",
        not(any(
            feature = "posix-cef-release",
            feature = "linux-namespace-comparison",
            feature = "posix-cef-relay-control"
        ))
    )) && !expected.is_empty();
    assert_eq!(render_owner(65534, || expected.to_owned()), local);
    assert!(!render_owner(65534, || format!("{expected}-replaced")));
}

#[test]
fn egl_requires_a_render_device_and_the_fatal_external_gpu_sandbox() {
    let mut tree = Tree::new(false);
    tree.nodes.insert(
        1,
        Node {
            role: Role::Browser,
            user: 1,
            net: 2,
            pid: 3,
        },
    );
    let gpu = [
        "--type=gpu-process",
        "--gpu-sandbox-failures-fatal=yes",
        "--use-gl=angle",
        "--use-angle=gl-egl",
    ];
    tree.graphics = false;
    assert!(tree.classify(1, &gpu).is_err());
    tree.graphics = true;
    assert_eq!(tree.classify(1, &gpu).unwrap(), Role::Child(b'g'));
    for i in 0..gpu.len() {
        let mut missing = gpu.to_vec();
        missing.remove(i);
        assert!(tree.classify(1, &missing).is_err());
    }
    for extra in [
        gpu[2],
        gpu[3],
        "--use-gl=disabled",
        "--disable-gpu-sandbox",
        "--use-angle=swiftshader",
        "--ignore-gpu-blocklist",
        "--enable-unsafe-swiftshader",
    ] {
        let mut duplicate = gpu.to_vec();
        duplicate.push(extra);
        assert!(tree.classify(1, &duplicate).is_err());
    }
    tree.native = false;
    assert!(tree.classify(1, &gpu).is_err());
}

#[test]
fn inherited_gl_options_do_not_attest_utilities_as_gpu_processes() {
    let mut tree = Tree::new(false);
    tree.nodes.insert(
        7,
        Node {
            role: Role::Browser,
            user: 1,
            net: 2,
            pid: 3,
        },
    );
    for (subtype, sandbox, role) in [
        ("network.mojom.NetworkService", "network", b'n'),
        ("storage.mojom.StorageService", "utility", b's'),
    ] {
        let service = format!("--utility-sub-type={subtype}");
        let guard = format!("--service-sandbox-type={sandbox}");
        let args = [
            "--type=utility",
            &service,
            &guard,
            "--use-angle=gl-egl",
            "--use-gl=angle",
        ];
        tree.graphics = false;
        assert!(tree.classify(7, &args).is_err());
        tree.graphics = true;
        assert_eq!(tree.classify(7, &args).unwrap(), Role::Child(role));
        for index in 0..args.len() {
            let mut incomplete = args.to_vec();
            incomplete.remove(index);
            assert!(tree.classify(7, &incomplete).is_err());
        }
        for extra in [
            args[3],
            args[4],
            "--use-gl=disabled",
            "--disable-gpu-sandbox",
        ] {
            let mut invalid = args.to_vec();
            invalid.push(extra);
            assert!(tree.classify(7, &invalid).is_err());
        }
        tree.native = false;
        assert!(tree.classify(7, &args).is_err());
        tree.native = true;
    }
}
