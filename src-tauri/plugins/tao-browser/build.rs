fn main() {
    println!("cargo:rerun-if-env-changed=TAOMNI_CEF_RUNTIME_SHA256");
    println!("cargo:rerun-if-env-changed=TAOMNI_CEF_ARM_INDEX");
    println!("cargo:rerun-if-changed=native/linux/gateway.c");
    println!("cargo:rerun-if-changed=native/macos/census.c");
    println!("cargo:rerun-if-changed=native/macos/browser_image.h");
    if std::env::var_os("CARGO_FEATURE_POSIX_CEF_CANDIDATE").is_some()
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
    {
        if cfg!(target_os = "macos") {
            cc::Build::new()
                .file("native/macos/census.c")
                .warnings(true)
                .warnings_into_errors(true)
                .compile("tao_mac_census");
        } else {
            println!(
                "cargo:warning=Darwin cross-check covers Rust only. Link the native observer on its target OS."
            );
        }
        return;
    }
    if std::env::var_os("CARGO_FEATURE_POSIX_CEF_CANDIDATE").is_none()
        || std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux")
    {
        return;
    }
    let slirp = pkg_config::Config::new()
        .atleast_version("4.7")
        .cargo_metadata(false)
        .probe("slirp")
        .expect("Building the isolated Linux gateway requires libslirp-dev >= 4.7");
    cc::Build::new()
        .file("native/linux/gateway.c")
        .includes(slirp.include_paths)
        .flag_if_supported("-std=c11")
        .warnings(true)
        .warnings_into_errors(true)
        .compile("tao_gateway");
    for dir in &slirp.link_paths {
        println!("cargo:rustc-link-search=native={}", dir.display());
    }
    // Bind the packet forwarding implementation into the signed host.
    // No runtime search for a replaceable libslirp near the CEF package.
    println!("cargo:rustc-link-lib=static=slirp");
    pkg_config::probe_library("glib-2.0").expect("libglib2.0-dev");
}
