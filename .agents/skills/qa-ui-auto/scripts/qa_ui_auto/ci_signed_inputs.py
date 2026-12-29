"""Invocation-signed module capabilities and their per-checkout inputs."""
from pathlib import Path

# capability -> (artifact/directory suffix, module slug, reusable workflow caller)
MODULES = {
    "signed-module": ("module", "hello-plugin", "signed-modular-packages"),
    "signed-mfa": ("mfa", "mfa", "signed-mfa-{os}"),
    "signed-vnc": ("vnc", "vnc-client", "signed-vnc-{os}"),
    "signed-rdp": ("rdp", "rdp-client", "signed-rdp-{os}"),
    "signed-local-rdp": ("rdp-server", "rdp-server", "signed-rdp-server-{os}"),
    "signed-local-vnc": ("vnc-server", "vnc-server", "signed-vnc-server"),
    "signed-local-servers": ("servers", "servers", "signed-servers"),
    "signed-local-voice": ("voice", "ai-voice-local", "signed-voice"),
    **{f"signed-{slug}": (slug, slug, f"signed-{slug}") for slug in (
        "mail", "screenshot", "sockscap", "calculator", "taoffice-video", "taoffice-pdf",
        "taoffice-excel", "taoffice-word", "taoffice-project", "taoffice-ppt", "taoffice-visio",
        "taoffice-image",
    )},
}


def input_paths(root: Path) -> dict[str, Path]:
    """Reconstruct the native environment paths without trusting another shard's files."""
    paths = {"QA_LOCAL_VOICE_AUDIO_ROOT": root / "official-voice-fixture"}
    for suffix, _, _ in MODULES.values():
        key = "LOCAL_VOICE" if suffix == "voice" else suffix.upper().replace("-", "_")
        paths[f"QA_SIGNED_{key}_ROOT"] = root / f"official-{suffix}-input"
    return paths
