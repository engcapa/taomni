import copy
import io
import json
import platform
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import ci_native_artifact as runtime
import native_build


class NativeArtifactTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(); self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()
        for obj, name, value in [(runtime, 'ROOT', self.root), (native_build, 'ROOT', self.root)]:
            patcher = patch.object(obj, name, value); patcher.start(); self.addCleanup(patcher.stop)
        for name, value in [('commit','head'), ('execution_identity',{'source_sha256':'source','runner_sha256':'runner'})]:
            patcher=patch.object(runtime,name,return_value=value);patcher.start();self.addCleanup(patcher.stop)
        arch = {'x86_64':'X64','amd64':'X64','arm64':'ARM64','aarch64':'ARM64'}[platform.machine().lower()]
        self.build = dict(id='native-build-test-debug', profile='debug', arch=arch, runner='test')
        self.selection = dict(head='head', identity={'source_sha256':'source','runner_sha256':'runner'}, builds=[self.build], run_id='123')
        self.entry = dict(build_id=self.build['id'], runner='test')
        self.binary = native_build.qa_binary()
        self.binary.parent.mkdir(parents=True)
        self.binary.write_bytes(b'test binary');self.binary.chmod(0o755)
        record=dict(identifier=native_build.QA_APP_ID, binary_sha256=native_build.binary_digest(self.binary), source_sha256='source',profile='debug',build_inputs={'original':'unchanged','recipe_sha256':native_build.recipe_identity(**native_build.module_build_options(self.build.get('capabilities', [])))})
        native_build.identity_path(self.binary).write_text(json.dumps(record))
        self.sidecar=self.binary.parent/'rdp-probe';self.sidecar.write_bytes(b'sidecar');self.sidecar.chmod(0o755)
        deps=self.binary.parent/'deps';deps.mkdir();(deps/'unused').write_bytes(b'object')
        self.archive=self.root/'runtime.tar.gz'

    def test_roundtrip_preserves_original_identity_sidecar_and_executable_mode(self):
        original=native_build.identity_path(self.binary).read_bytes()
        runtime.export(self.archive,self.selection,self.build)
        self.binary.unlink();self.sidecar.unlink()
        runtime.install(self.archive,self.selection,self.entry)
        self.assertEqual(native_build.identity_path(self.binary).read_bytes(),original)
        self.assertEqual(self.sidecar.read_bytes(),b'sidecar')
        self.assertTrue(self.binary.stat().st_mode & 0o100)
        with tarfile.open(self.archive) as tar:
            self.assertFalse(any('/deps/' in m.name for m in tar.getmembers()))

    def test_wrong_invocation_is_rejected(self):
        runtime.export(self.archive,self.selection,self.build)
        wrong=copy.deepcopy(self.selection);wrong['run_id']='456'
        with self.assertRaisesRegex(ValueError,'identity differs'):
            runtime.install(self.archive,wrong,self.entry)

    @unittest.skipUnless(platform.system() == 'Linux', 'Linux baseline runtime')
    def test_linux_baseline_import_preserves_build_identity_on_newer_runner(self):
        self.build.update(runner='ubuntu-22.04', platform_key='linux')
        self.entry.update(runner='ubuntu-26.04', platform_key='linux')
        original = native_build.identity_path(self.binary).read_bytes()
        runtime.export(self.archive, self.selection, self.build)
        record = runtime.install(self.archive, self.selection, self.entry)
        self.assertEqual(record['runner'], 'ubuntu-22.04')
        self.assertEqual(native_build.identity_path(self.binary).read_bytes(), original)

    def test_foreign_runner_and_architecture_are_rejected(self):
        runtime.export(self.archive, self.selection, self.build)
        self.entry['runner'] = 'unknown-runner'
        with self.assertRaisesRegex(ValueError, 'runner combination'):
            runtime.install(self.archive, self.selection, self.entry)
        self.entry['runner'] = self.build['runner']
        self.build['arch'] = 'foreign-arch'
        with self.assertRaisesRegex(ValueError, 'architecture'):
            runtime.install(self.archive, self.selection, self.entry)

    def test_tampered_sidecar_is_rejected_before_publish(self):
        runtime.export(self.archive,self.selection,self.build)
        with tarfile.open(self.archive) as tar:
            contents=[(m,tar.extractfile(m).read()) for m in tar.getmembers()]
        with tarfile.open(self.archive,'w:gz') as tar:
            for m,data in contents:
                if m.name.endswith('/rdp-probe'):data=b'tampered';m.size=len(data)
                tar.addfile(m,io.BytesIO(data))
        with self.assertRaisesRegex(ValueError,'checksum'):
            runtime.install(self.archive,self.selection,self.entry)
        self.assertEqual(self.sidecar.read_bytes(),b'sidecar')

    def test_no_traversal_or_foreign_profile(self):
        for name in ('../outside','/absolute','src-tauri/target/qa-ui-auto/debug/../../escape','C:/escape','src-tauri/target/qa-ui-auto/release/taomni'):
            self.assertFalse(runtime.allowed(name,'debug'),name)

    def test_signed_mail_build_rejects_legacy_runtime_from_matching_source(self):
        reusable = self.root / 'reusable.tar.gz'
        runtime.export_reusable(reusable, self.selection, self.build)
        self.build['capabilities'] = ['signed-mail']
        with self.assertRaisesRegex(ValueError, 'build recipe differs'):
            runtime.export(self.archive, self.selection, self.build)
        with self.assertRaisesRegex(ValueError, 'identity differs'):
            runtime.install_reusable(reusable, self.selection, self.build)
        self.build['capabilities'].append('legacy-mail-imap')
        runtime.install_reusable(reusable, self.selection, self.build)

    def test_reusable_roundtrip_serves_new_run_and_rejects_recipe_or_source_drift(self):
        reusable = self.root / 'reusable.tar.gz'
        runtime.export_reusable(reusable, self.selection, self.build)
        self.binary.unlink()
        self.sidecar.unlink()
        other_run = copy.deepcopy(self.selection)
        other_run.update(run_id='999', head='other-commit')
        other_run['identity'] = {'source_sha256': 'source', 'runner_sha256': 'different-runner'}
        with patch.object(runtime, 'commit', return_value='other-commit'), \
             patch.object(runtime, 'execution_identity', return_value=other_run['identity']):
            runtime.install_reusable(reusable, other_run, self.build)
            runtime.export(self.archive, other_run, self.build)
        self.assertTrue(self.binary.is_file())
        self.assertEqual(self.sidecar.read_bytes(), b'sidecar')
        # Per-run export still strictly binds the new invocation.
        with patch.object(runtime, 'commit', return_value='other-commit'), \
             patch.object(runtime, 'execution_identity', return_value=other_run['identity']):
            runtime.install(self.archive, other_run, self.entry)
        with self.assertRaisesRegex(ValueError, 'identity differs'):
            runtime.install(self.archive, self.selection, self.entry)

        # Reject recipe drift and source drift on reusable archive.
        with patch.object(native_build, 'recipe_identity', return_value='drifted-recipe'):
            with patch.object(runtime, 'commit', return_value='other-commit'), \
                 patch.object(runtime, 'execution_identity', return_value=other_run['identity']):
                with self.assertRaisesRegex(ValueError, 'identity differs'):
                    runtime.install_reusable(reusable, other_run, self.build)
        other_run['identity'] = {'source_sha256': 'changed-source', 'runner_sha256': 'different-runner'}
        with patch.object(runtime, 'commit', return_value='other-commit'), \
             patch.object(runtime, 'execution_identity', return_value=other_run['identity']):
            with self.assertRaisesRegex(ValueError, 'identity differs'):
                runtime.install_reusable(reusable, other_run, self.build)

    def test_main_uses_reusable_archive_without_building_and_fails_closed_on_corruption(self):
        reusable = self.root / 'reusable.tar.gz'
        selection_path = self.root / 'selection.json'
        selection_path.write_text(json.dumps(self.selection), encoding='utf-8')
        # Cache miss builds once and populates both archives.
        with patch.object(native_build, 'build_qa') as build_qa, \
             patch('sys.argv', ['ci_native_artifact.py', '--selection', str(selection_path),
                                '--build', self.build['id'], '--archive', str(self.archive),
                                '--reusable-archive', str(reusable)]):
            runtime.main()
            build_qa.assert_called_once_with(release=False, signed_mail=False, modular_release=False, rdp_probe=False)
        self.assertTrue(reusable.is_file())
        self.binary.unlink()
        self.sidecar.unlink()
        with patch.object(native_build, 'build_qa') as build_qa, \
             patch('sys.argv', ['ci_native_artifact.py', '--selection', str(selection_path),
                                '--build', self.build['id'], '--archive', str(self.archive),
                                '--reusable-archive', str(reusable)]):
            runtime.main()
            build_qa.assert_not_called()
        self.assertTrue(self.binary.is_file())
        reusable.write_bytes(b'corrupt-archive')
        with self.assertRaises(tarfile.TarError), \
             patch.object(native_build, 'build_qa') as build_qa, \
             patch('sys.argv', ['ci_native_artifact.py', '--selection', str(selection_path),
                                '--build', self.build['id'], '--archive', str(self.archive),
                                '--reusable-archive', str(reusable)]):
            runtime.main()
            build_qa.assert_not_called()
