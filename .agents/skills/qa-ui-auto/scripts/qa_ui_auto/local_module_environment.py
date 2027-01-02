"""Keep the ephemeral module build out of CI, releases and other trust domains."""
PINS = "TAOMNI_LOCAL_QA_MODULE_PINS"


def require_local(env, *, allow_pins=False):
    forbidden = {
        "CI", "GITHUB_ACTIONS", "GITHUB_WORKFLOW", "TAURI_CONFIG",
        "TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD",
        "TAURI_PRIVATE_KEY", "TAURI_KEY_PASSWORD", "TAOMNI_CEF_QA_PUBLIC",
        "CARGO_FEATURE_QA_RELEASE_TRUST_GATES",
    }
    if not allow_pins:
        forbidden.add(PINS)
    if any(env.get(k) for k in forbidden) or any(
            value and (key.startswith("TAOMNI_CEF_") and "PIN" in key or
                       key.startswith("TAOMNI_") and "SIGNING" in key)
            for key, value in env.items()):
        raise ValueError("Local QA refuses CI, signing credentials and other package trust inputs")
