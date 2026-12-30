"""Stage signed Local Voice and the verified speech fixture for the native case."""

import hashlib
import json
import os
from pathlib import Path
import platform
import runpy
import shutil
import struct
import wave
import subprocess
import zipfile

from native_build import QA_APP_ID
from tauri_webdriver import native_isolation_env

from .backup_policy import isolated_data_root
from ..module_qa_versions import VOICE_LIFECYCLE_CASE
from .module_signed_archive import load_artifact, platform_key, setup_business_lifecycle

CASE = "TC-MODULES-067"
SLUG = "ai-voice-local"


def create_private(path: Path):
    """Give the owner a new local input regardless of the runner's default mask."""
    flags = os.O_CREAT | os.O_EXCL | os.O_WRONLY | getattr(os, "O_BINARY", 0)
    return os.fdopen(os.open(path, flags, 0o600), "wb")


def stage_owner_fixture(root: Path, audio: Path, cache: Path, pcm: Path) -> str:
    """Canonical PCM16 from the existing pinned speech sample. No fetch."""
    tool = runpy.run_path(str(root / "scripts/voice-fixture.py"))
    source = audio / "jfk.wav"
    if source.stat().st_size > 2_000_000 or tool["digest"](source) != tool["WAV_SHA"]:
        raise RuntimeError("Local Voice source sample changed")
    samples = tool["pcm_f32"](source)
    if not 4000 * 4 <= len(samples) <= 480000 * 4 or len(samples) % 4 or samples != pcm.read_bytes():
        raise RuntimeError("Local Voice samples do not match the signed-module fixture")
    target = cache / "taomni/agent-voice-fixture/brief.wav"
    target.parent.mkdir(parents=True, exist_ok=True)
    frames = bytearray()
    for (value,) in struct.iter_unpack("<f", samples):
        if not -1 <= value <= 1:
            raise RuntimeError("Invalid speech sample")
        frames.extend(struct.pack("<h", min(32767, round(value * 32768))))
    with create_private(target) as output, wave.open(output, "wb") as wav:
        wav.setparams((1, 2, 16000, 0, "NONE", "not compressed"))
        wav.writeframes(frames)
    return tool["digest"](target)


def setup(ctx):
    if ctx.case_id not in {CASE, VOICE_LIFECYCLE_CASE}:
        raise RuntimeError(f"The signed Local Voice fixture belongs to {CASE} or {VOICE_LIFECYCLE_CASE}")
    source = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    root = Path(__file__).resolve().parents[6]
    manifest = json.loads((root / "src-tauri/plugins" / SLUG / "module.json").read_text(encoding="utf-8"))
    package = Path(os.environ["QA_SIGNED_LOCAL_VOICE_ROOT"])
    receipt, archive, signature, _ = load_artifact(package, source, platform_key(), SLUG, version=manifest["version"])
    host = manifest["entry"]["host"] + (".exe" if platform.system() == "Windows" else "")
    with zipfile.ZipFile(archive) as zipped, zipped.open(host) as executable:
        receipt["hostSha256"] = hashlib.file_digest(executable, "sha256").hexdigest()

    data = isolated_data_root(ctx)
    isolation = native_isolation_env(Path(ctx.report_root))
    cache = (Path(isolation["NEWMOB_CACHE_DIR"]) / QA_APP_ID
             if "NEWMOB_CACHE_DIR" in isolation else Path(isolation["XDG_CACHE_HOME"]))
    audio = Path(os.environ["QA_LOCAL_VOICE_AUDIO_ROOT"])
    inputs = json.loads((audio / "fixture.json").read_text(encoding="utf-8"))
    model = Path("taomni/models/whisper-base") / inputs["model_sha256"] / "ggml-base.bin"
    weights = audio / QA_APP_ID / model
    with weights.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != model.parent.name:
            raise RuntimeError("Local Voice model hash changed after preparation")
    (cache / model).parent.mkdir(parents=True, exist_ok=True)
    with weights.open("rb") as stream, create_private(cache / model) as output:
        shutil.copyfileobj(stream, output)
    ctx.local_voice_model_path = (cache / model).resolve()
    ctx.local_voice_model_sha256 = model.parent.name

    data.mkdir(parents=True, exist_ok=True)
    pcm = data / "qa-local-voice.f32le"
    shutil.copyfile(audio / "jfk.f32", pcm)

    if ctx.case_id == CASE:
        ctx.values["local_voice_review_sha256"] = stage_owner_fixture(root, audio, cache, pcm)
        receipt["ownerWaveSha256"] = ctx.values["local_voice_review_sha256"]

    owned = Path(ctx.case_dir).resolve() / "signed-local-voice"
    owned.mkdir()
    destination = owned / archive.name
    shutil.copyfile(archive, destination)
    (owned / "provenance.json").write_text(json.dumps({
        **receipt, "inputs": inputs, "pcmSha256": hashlib.sha256(pcm.read_bytes()).hexdigest(),
    }, indent=2) + "\n", encoding="utf-8")
    ctx.values.update(
        local_voice_archive=destination.as_posix(),
        local_voice_signature=signature,
        local_voice_host=(data / "plugins" / SLUG / "versions" / manifest["version"] / host).as_posix(),
        local_voice_host_sha256=receipt["hostSha256"],
    )
    if ctx.case_id == VOICE_LIFECYCLE_CASE:
        setup_business_lifecycle(
            ctx, SLUG, package, owned, receipt, archive, prefix="local_voice", frontend_path=None,
        )
