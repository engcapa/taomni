"""Check inert candidate contents against the trusted checkout before any keys are used."""
import filecmp
import json
import os
import pathlib
import shutil
import sys

if not __debug__:
    raise RuntimeError("Official package verification requires Python assertions")

sys.path.insert(0, 'scripts')
sys.path.insert(0, '.agents/skills/qa-ui-auto/scripts')
from qa_ui_auto.module_qa_versions import lifecycle_versions
from local_voice_runtime import runtime_files, verify_runtime
import sockscap_linux_resource as linux_capture
import sockscap_redirector_resource as redirector
import sockscap_windows_resource as windows_capture
import sockscap_xray_resource as xray
root = pathlib.Path(sys.argv[1])
module = os.environ['QA_MODULE']
assert module in {'hello-plugin', 'calculator', 'mfa', 'mail', 'vnc-client', 'vnc-server', 'rdp-client', 'rdp-server', 'screenshot', 'servers', 'ai-voice-local', 'sockscap', 'taoffice-video', 'taoffice-pdf', 'taoffice-excel', 'taoffice-word', 'taoffice-project', 'taoffice-ppt', 'taoffice-visio', 'taoffice-image'}, 'Unknown official QA module'
assert root.is_dir() and not root.is_symlink(), 'Invalid candidate directory'
observed = json.loads((root / 'candidate-source.json').read_text(encoding='utf-8'))
assert observed == {'sourceSha': os.environ['MODULE_SOURCE_SHA'], 'platform': os.environ['MODULE_PLATFORM'], 'module': module}
assert not any(p.is_symlink() for p in root.rglob('*'))

def check_payload(slug, folder, version=None):
    trusted_source = pathlib.Path('src-tauri/plugins') / slug
    expected = json.loads((trusted_source / 'module.json').read_text(encoding='utf-8'))
    platform = os.environ['MODULE_PLATFORM']
    if expected['entry'].get('host') and platform.startswith('windows'):
        expected['entry']['host'] += '.exe'
    assert expected['id'] == 'taomni-plugin-' + slug
    binaries = set(runtime_files(slug, platform))
    if host := expected['entry'].get('host'):
        binaries.add(host)
    if slug == 'vnc-client' and platform == 'windows-x86_64':
        binaries.add('taomni-vnc-key-helper.exe')
    payload = root / folder
    resources = set(redirector.files(slug, platform))
    if slug == 'taoffice-project':
        sys.path.insert(0, str(trusted_source / 'packaging'))
        from project_source import verify as verify_project_source
        resources.update(verify_project_source(payload, os.environ['MODULE_SOURCE_SHA']))
    if slug == 'taoffice-video' and expected['entry'].get('host'):
        sys.path.insert(0, str(trusted_source / 'packaging'))
        from stage import runtime_files as media_files, verify_payload as verify_media
        resources.update(media_files(platform))
        verify_media(platform, payload)
    if slug == 'sockscap':
        resources.update(xray.files(platform))
        xray.verify(trusted_source, platform, payload)
        if platform == 'windows-x86_64':
            resources.update(windows_capture.files(trusted_source))
            windows_capture.verify(trusted_source, payload)
        resources.update(linux_capture.files(slug, platform))
    allowed = {'module.json', *binaries, *resources}
    frontend = expected['entry'].get('frontend')
    if frontend and slug not in {'vnc-client', 'rdp-client', 'mail', 'mfa', 'screenshot', 'sockscap',
                                 'calculator', 'rdp-server', 'vnc-server', 'servers', 'taoffice-pdf', 'taoffice-excel', 'taoffice-word', 'taoffice-project', 'taoffice-ppt', 'taoffice-visio', 'taoffice-image', 'taoffice-video'}:
        assert (trusted_source / frontend).is_file()
        for source in (trusted_source / 'frontend').rglob('*'):
            assert not source.is_symlink()
            if source.is_file():
                allowed.add(source.relative_to(trusted_source).as_posix())
    verify_runtime(slug, platform, payload)
    redirector.verify(slug, platform, trusted_source, payload)
    linux_capture.verify(slug, platform, payload)
    manifest = json.loads((payload / 'module.json').read_text(encoding='utf-8'))
    expected_version = expected['version'] if version is None else version
    assert manifest == {**expected, 'version': expected_version}, 'Candidate metadata differs from the trusted official contract'
    files = {p.relative_to(payload).as_posix() for p in payload.rglob('*') if p.is_file()}
    assert files == allowed, 'Unexpected files in official QA payload'
    for relative in allowed - {'module.json'} - binaries - resources:
        assert (payload / relative).read_bytes() == (trusted_source / relative).read_bytes(), 'Candidate changed official frontend without a trusted revision'
    return expected

expected = check_payload(module, 'unsigned-module')
if os.environ['MODULE_LEGACY_ROSTER'] == 'true':
    assert module == 'hello-plugin'
    check_payload('mfa', 'unsigned-roster-mfa')
if module == 'hello-plugin' or os.environ['MODULE_LIFECYCLE'] == 'true':
    previous_version, failing_version = lifecycle_versions(module, expected['version'])
    check_payload(module, 'unsigned-previous', previous_version)
    binary = expected['entry']['host']
    assert not filecmp.cmp(root / 'unsigned-module' / binary, root / 'unsigned-previous' / binary, shallow=False), f'Previous {module} host must be independently compiled'
    # This signed test input deliberately changes only the declared
    # version. The binary will reject the host handshake, exercising
    # recovery through the actual installer and verified registry.
    failing = root / 'handshake-failure'
    shutil.copytree(root / 'unsigned-module', failing)
    (failing / 'module.json').write_text(json.dumps({**expected, 'version': failing_version}), encoding='utf-8')
    assert filecmp.cmp(root / 'unsigned-module' / binary, failing / binary, shallow=False), 'Handshake fixture must use the current host'
