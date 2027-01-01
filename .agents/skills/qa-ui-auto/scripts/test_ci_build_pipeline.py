"""Contracts for independent build consumers and the retained Rust test union."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

import yaml

ROOT = Path(__file__).resolve().parents[4]


class BuildPipelineTests(unittest.TestCase):
    def test_windows_native_cache_restore_never_crosses_runner_images(self):
        workflow = yaml.safe_load((ROOT / '.github/workflows/qa-ui-auto-entry.yml').read_text())
        steps = workflow['jobs']['entry']['steps']
        scope = next(s for s in steps if s.get('id') == 'windows-cache-scope')
        self.assertIn("runner.os == 'Windows'", scope['if'])
        script = scope['run'].split('\n', 1)[1].rsplit('\nPY', 1)[0]
        for image, expected_scope in [('20261116.315.1', 'image-20261116.315.1'),
                                      ('20261109.311.1', 'image-20261109.311.1'), ('', 'run-17-2')]:
            with self.subTest(image=image), tempfile.TemporaryDirectory() as directory:
                output = Path(directory) / 'output'
                env = dict(os.environ, ImageVersion=image, GITHUB_OUTPUT=str(output),
                           QA_CACHE_PLATFORM='windows', GITHUB_RUN_ID='17', GITHUB_RUN_ATTEMPT='2')
                subprocess.run([sys.executable, '-c', script], env=env, check=True)
                self.assertEqual(output.read_text(), f'platform=windows-{expected_scope}\n')
        expected_key = '${{ steps.windows-cache-scope.outputs.platform || matrix.cache_key }}'
        dependencies = next(s for s in steps if s.get('uses') == 'swatinem/rust-cache@v2')
        self.assertIn(expected_key, dependencies['with']['shared-key'])
        reusable = next(s for s in steps if s.get('id') == 'reusable-key')
        self.assertIn('steps.windows-cache-scope.outputs.platform', reusable['env']['QA_PLATFORM_KEY'])
        self.assertLess(steps.index(scope), steps.index(reusable))

    def test_compiled_workspace_caches_require_the_current_build_inputs(self):
        entry = yaml.safe_load((ROOT / '.github/workflows/qa-ui-auto-entry.yml').read_text())
        steps = entry['jobs']['entry']['steps']
        cache = next(step['with'] for step in steps if step.get('id') == 'reusable-runtime-cache')
        self.assertEqual(cache['key'], '${{ steps.reusable-key.outputs.key }}')
        self.assertNotIn('restore-keys', cache)
        performance = yaml.safe_load((ROOT / '.github/workflows/qa-workspace-performance.yml').read_text())
        perf_steps = next(job['steps'] for job in performance['jobs'].values() if 'steps' in job)
        self.assertFalse(any(step.get('with', {}).get('path') == 'src-tauri/target/qa-ui-auto'
                             for step in perf_steps))
        for consumer in (steps, perf_steps):
            dependencies = next(step['with'] for step in consumer
                                if step.get('uses') == 'swatinem/rust-cache@v2')
            self.assertIs(dependencies['cache-targets'], True)
            self.assertIs(dependencies['cache-workspace-crates'], False)

    def test_frontend_regressions_run_in_parallel_sharded_job_and_keep_original_log(self):
        entry = yaml.safe_load((ROOT / '.github/workflows/qa-ui-auto-entry.yml').read_text())
        entry_steps = entry['jobs']['entry']['steps']
        self.assertIsNone(
            next((s for s in entry_steps if s.get('name') == 'Frontend behavior unit regressions'), None)
        )
        platforms = yaml.safe_load((ROOT / '.github/workflows/qa-ui-auto-platforms.yml').read_text())
        job = platforms['jobs']['frontend-contracts']
        self.assertEqual(job['needs'], 'plan')
        self.assertEqual(job['strategy']['matrix']['shard'], [1, 2, 3, 4])
        self.assertNotIn("pull_request", job['if'])
        self.assertIn("github.event_name == 'schedule'", job['if'])
        steps = job['steps']
        refactor_step = next(s for s in steps if s.get('name') == 'Frontend refactor and QA script unit contracts')
        self.assertEqual(refactor_step['if'], 'matrix.shard == 1')
        self.assertIn('pnpm exec tsc -b', refactor_step['run'])
        self.assertIn('pnpm check:refactor', refactor_step['run'])
        self.assertEqual(platforms['jobs']['execute-macos-native']['with']['max_parallel'], "${{ needs.plan.outputs.macos_batch != '' && 2 || contains(needs.plan.outputs.macos_native_matrix, 'signed-') && (needs.plan.outputs.has_macos_browser == 'true' && 1 || 2) || 4 }}")
        vitest_step = next(s for s in steps if s.get('name') == 'Frontend Vitest unit regressions')
        self.assertIn('pnpm exec vitest run --shard=${{ matrix.shard }}/4', vitest_step['run'])
        # No path filters: the final candidate must retain the complete frontend
        # unit suite across shards, including the newly merged mail/editor lifecycle tests.
        self.assertEqual(vitest_step['run'].count('pnpm exec vitest run'), 1)
        upload = next(s for s in steps if s.get('name') == 'Retain frontend contract logs')
        self.assertIn('qa-build-output/frontend-unit-contracts.log', upload['with']['path'])
        self.assertIn('frontend-contracts', platforms['jobs']['summarize']['needs'])
        for platform in ('linux', 'windows', 'macos'):
            self.assertNotIn('frontend-contracts', platforms['jobs'][f'execute-{platform}-native']['needs'])

    def test_focused_native_runs_still_check_frontend_build_inputs(self):
        jobs = yaml.safe_load((ROOT / '.github/workflows/qa-ui-auto-platforms.yml').read_text())['jobs']
        checks = jobs['selected-build-checks']
        self.assertEqual(checks['needs'], 'plan')
        self.assertIn("inputs.scope == 'selected'", checks['if'])
        self.assertIn("needs.plan.outputs.has_native == 'true'", checks['if'])
        self.assertNotIn("pull_request", checks['if'])
        self.assertIn("github.event_name != 'schedule'", checks['if'])
        self.assertEqual(checks['steps'][0]['with']['ref'], '${{ needs.plan.outputs.head }}')
        self.assertIn('pnpm exec tsc -b && pnpm check:refactor',
                      [step.get('run') for step in checks['steps']])
        self.assertIn('selected-build-checks', jobs['summarize']['needs'])

    def test_failed_contracts_cannot_leave_a_passing_aggregate(self):
        jobs = yaml.safe_load((ROOT / '.github/workflows/qa-ui-auto-platforms.yml').read_text())['jobs']
        step = next(s for s in jobs['summarize']['steps'] if s.get('name') == 'Include supporting job results')
        self.assertEqual(step["run"], "python -m qa_ui_auto.ci_job_results")
        self.assertIn("macos_batch", step["env"]["QA_MACOS_BATCH_REQUIRED"])
        for status, expected in [('success', True), ('failure', False), ('cancelled', False),
                                 ('abandoned', False), ('skipped', True)]:
            with self.subTest(status=status), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp); report = root / 'qa-ui-auto-report'; report.mkdir()
                summary = report / 'ci-summary.json'
                summary.write_text(json.dumps({'passed': True, 'report_ok': True, 'infrastructure_errors': [], 'failures': []}))
                env = dict(os.environ, QA_JOB_RESULTS=json.dumps({'native-contracts': {'result': status}}),
                           GITHUB_STEP_SUMMARY=str(root / 'step-summary.md'))
                env["PYTHONPATH"] = str(Path(__file__).resolve().parent)
                result = subprocess.run([sys.executable, "-m", "qa_ui_auto.ci_job_results"],
                                        cwd=root, env=env, capture_output=True)
                self.assertEqual(result.returncode, 0 if expected else 1, result.stderr)
                data = json.loads(summary.read_text())
                self.assertEqual(data['passed'], expected)
                self.assertEqual(data['report_ok'], expected)
                self.assertEqual(data['job_results']['native-contracts'], status)
                if not expected:
                    self.assertEqual(data['failures'][0]['case'], 'infrastructure')
                    self.assertEqual(data['infrastructure_errors'][0]['entry'], 'native-contracts')

    def test_each_platform_waits_for_its_producer_and_native_shards_wait_on_owned_artifacts(self):
        jobs = yaml.safe_load((ROOT / '.github/workflows/qa-ui-auto-platforms.yml').read_text())['jobs']
        for platform in ('linux', 'windows', 'macos'):
            for lane in ("shared", "independent"):
                producer = f"packages-{platform}-{lane}"
                self.assertIn(producer, jobs["summarize"]["needs"])
                matrix = jobs[producer]
                if platform == "macos":
                    cap = "${{ needs.plan.outputs.macos_batch != '' && 3 || 2 }}" if lane == "shared" else 2
                    self.assertEqual(jobs[producer]["with"]["max_parallel"], cap)
                    self.assertIn("macos-exports", jobs[producer]["needs"])
                    self.assertEqual(jobs[producer]["uses"], "./.github/workflows/qa-macos-packages.yml")
                    self.assertEqual(jobs[producer]["with"]["matrix"], "${{ needs.plan.outputs.macos_" + lane + " }}")
                    matrix = yaml.safe_load((ROOT / jobs[producer]["uses"]).read_text())["jobs"]["packages"]
                    self.assertEqual(matrix["strategy"]["matrix"], "${{ fromJSON(inputs.matrix) }}")
                    self.assertEqual(matrix["strategy"]["max-parallel"], "${{ inputs.max_parallel }}")
                    self.assertEqual(matrix["with"]["staged_macos_host"], "${{ matrix.staged }}")
                    self.assertEqual(matrix["with"]["native_builds"], "${{ inputs.native_builds }}")
                else:
                    self.assertEqual(matrix["strategy"]["matrix"],
                                     "${{ fromJSON(needs.plan.outputs." + platform + "_" + lane + ") }}")
                self.assertFalse(matrix["strategy"]["fail-fast"])
                self.assertEqual(jobs[producer]["with"]["native_builds"],
                                 "${{ needs.plan.outputs." + platform + "_build_matrix }}")
                self.assertIn("github.event_name != 'pull_request'", jobs[producer]["if"])
            extra = f"execute-{platform}-native-extra"
            self.assertIn(extra, jobs["summarize"]["needs"])
            expected_needs = ["plan", f"build-{platform}", f"packages-{platform}-shared"]
            if platform == "macos":
                expected_needs.insert(2, "macos-exports")
                expected_needs.append("packages-macos-independent")
            self.assertEqual(jobs[extra]["needs"], expected_needs)
            self.assertIn("!cancelled()", jobs[extra]["if"])
            self.assertEqual(jobs[extra]["with"]["matrix"], "${{ needs.plan.outputs." + platform + "_extra }}")
            # Native shards start as soon as their own platform build exists;
            # optional signed modules are awaited per shard by artifact name so a
            # cancelled macOS module can no longer skip Linux/Windows native QA.
            producers = ['plan', f'build-{platform}']
            if platform == 'macos':
                producers.append('macos-exports')
            self.assertEqual(jobs[f'execute-{platform}-native']['needs'], producers)
            self.assertNotIn('signed-', jobs[f'execute-{platform}-native']['if'])
            self.assertIn(f'execute-{platform}-native', jobs['summarize']['needs'])
            self.assertIn(f'build-{platform}', jobs['summarize']['needs'])
        entry = yaml.safe_load((ROOT / '.github/workflows/qa-ui-auto-entry.yml').read_text())
        waits = [step for step in entry['jobs']['entry']['steps']
                 if step.get('uses') == './.github/actions/qa-wait-artifact']
        self.assertEqual(len(waits), 1)
        self.assertIn("matrix.mode == 'native'", waits[0]['if'])
        self.assertEqual(waits[0]['with'], {
            'platform': '${{ steps.module_platform.outputs.platform }}', 'artifact-key': '${{ inputs.artifact_key }}',
            'capabilities': '${{ steps.signed-capabilities.outputs.capabilities }}',
        })
        self.assertNotIn('continue-on-error', waits[0])
        self.assertEqual(jobs['native-contracts']['needs'], 'plan')
        self.assertIn('native-contracts', jobs['summarize']['needs'])
        self.assertIn('tool-contracts', jobs['summarize']['needs'])
        self.assertNotIn("live-shard-collector", jobs)
        self.assertIn("test_ci_live_monitor", str(jobs["tool-contracts"]))
        self.assertNotIn('Validate QA tools', [s.get('name') for s in jobs['plan']['steps']])

    def test_pinned_browser_mail_excludes_only_mail_from_the_invocation_wait(self):
        jobs = yaml.safe_load((ROOT / '.github/workflows/qa-ui-auto-platforms.yml').read_text())['jobs']
        plan = jobs['plan']
        self.assertEqual(plan['outputs']['pinned_browser_mail'], '${{ steps.browser_mail.outputs.enabled }}')
        pin_plan = next(step for step in plan['steps'] if step.get('id') == 'browser_mail')
        self.assertEqual(pin_plan['run'], 'python -m qa_ui_auto.browser_mail plan qa-ui-auto-report/selection.json')
        split = next(s for s in plan["steps"] if s.get("id") == "lanes")
        self.assertEqual(split["env"]["QA_PINNED_MAIL"], "${{ steps.browser_mail.outputs.enabled }}")
        self.assertEqual(jobs["execute-linux-native-extra"]["with"]["pinned_browser_mail"],
                         jobs["execute-linux-native"]["with"]["pinned_browser_mail"])
        linux = jobs['execute-linux-native']['with']
        self.assertEqual(linux['pinned_browser_mail'], "${{ needs.plan.outputs.pinned_browser_mail == 'true' }}")
        for platform in ('windows', 'macos'):
            self.assertNotIn('pinned_browser_mail', jobs[f'execute-{platform}-native']['with'])

        entry = yaml.safe_load((ROOT / '.github/workflows/qa-ui-auto-entry.yml').read_text())
        steps = entry['jobs']['entry']['steps']
        select = next(s for s in steps if s.get('id') == 'signed-capabilities')
        wait = next(s for s in steps if s.get('uses') == './.github/actions/qa-wait-artifact')
        pin = next(s for s in steps if s.get('name') == 'Fetch pinned production-signed Mail for Linux browser compatibility')
        self.assertEqual(select['env']['QA_SIGNED_CAPABILITIES'], '${{ toJSON(matrix.capabilities) }}')
        self.assertEqual(select['env']['QA_PINNED_BROWSER_MAIL'], '${{ inputs.pinned_browser_mail }}')
        self.assertIn("inputs.operation == 'run'", select['if'])
        self.assertIn("matrix.mode == 'native'", select['if'])
        self.assertIn('inputs.pinned_browser_mail', pin['if'])
        self.assertIn("matrix.mode == 'native'", pin['if'])
        self.assertIn("inputs.operation == 'run'", pin['if'])
        self.assertIn("contains(matrix.capabilities, 'signed-mail')", pin['if'])
        self.assertEqual(pin['run'], 'python -m qa_ui_auto.browser_mail fetch qa-ui-auto-report/official-mail-input')
        self.assertLess(steps.index(select), steps.index(wait))
        self.assertLess(steps.index(pin), steps.index(wait))
        self.assertNotIn('continue-on-error', select)
        self.assertNotIn('continue-on-error', pin)
        self.assertFalse(any(s.get('with', {}).get('path') == 'qa-ui-auto-report/official-mail-input' for s in steps))

        script = select['run'].split('\n', 1)[1].rsplit('\nPY', 1)[0]
        for pinned in ('false', 'true'):
            for capabilities in (['display', 'signed-mail', 'signed-mfa', 'signed-taoffice-image'],
                                 ['signed-rdp'], ['signed-mail'], []):
                with self.subTest(pinned=pinned, capabilities=capabilities), tempfile.TemporaryDirectory() as directory:
                    output = Path(directory) / 'output'
                    env = dict(os.environ, QA_SIGNED_CAPABILITIES=json.dumps(capabilities),
                               QA_PINNED_BROWSER_MAIL=pinned, GITHUB_OUTPUT=str(output))
                    subprocess.run([sys.executable, '-B', '-c', script], env=env, check=True)
                    key, raw = output.read_text().strip().split('=', 1)
                    self.assertEqual(key, 'capabilities')
                    self.assertEqual(json.loads(raw), [
                        cap for cap in capabilities if not (pinned == 'true' and cap == 'signed-mail')
                    ])

    def test_exact_manual_failure_pairs_keep_their_original_capability_scope(self):
        workflow = yaml.safe_load((ROOT / '.github/workflows/qa-ui-auto-platforms.yml').read_text())
        inputs = workflow[True]['workflow_dispatch']['inputs']
        self.assertIn('qa-retry-pairs-v1', inputs['base']['description'])
        self.assertEqual(inputs['exact_cases']['type'], 'boolean')
        plan = next(s for s in workflow['jobs']['plan']['steps'] if s.get('id') == 'plan')
        self.assertEqual(plan['env']['QA_BASE'], '${{ inputs.base }}')
        self.assertEqual(plan['env']['QA_EXACT_CASES'], '${{ inputs.exact_cases }}')
        self.assertIn('inputs.exact_cases', plan['env']['QA_TAGS'])

    def test_rust_cache_prunes_targets_reusable_runtime_cache_replaces_raw_target_and_windows_contracts_decouple(self):
        entry = yaml.safe_load((ROOT / '.github/workflows/qa-ui-auto-entry.yml').read_text())
        steps = entry['jobs']['entry']['steps']
        names = [s.get('name') for s in steps]
        self.assertNotIn('Native QA workspace cache', names)
        self.assertNotIn('Native Rust contracts cache', names)
        reusable = next(s for s in steps if s.get('name') == 'Native QA reusable runtime cache')
        self.assertEqual(reusable['id'], 'reusable-runtime-cache')
        rust_cache = next(s for s in steps if str(s.get('uses', '')).startswith('swatinem/rust-cache@'))
        self.assertTrue(rust_cache['with']['cache-targets'])
        self.assertFalse(rust_cache['with'].get('cache-on-failure', False))
        self.assertIn('steps.reusable-runtime.outputs.available', rust_cache['if'])
        self.assertIn("steps.branch-cargo-restore.outcome != 'success'", rust_cache['if'])
        self.assertIn('-sockscap', rust_cache['with']['shared-key'])
        self.assertIn("!(runner.os == 'Linux' && inputs.operation == 'contracts')", str(rust_cache['with']['save-if']))
        self.assertNotIn('lookup-only', rust_cache['with'])
        self.assertIn("steps.branch-cargo-restore.outcome != 'success'", rust_cache['with']['save-if'])
        self.assertNotIn('steps.branch-cargo-key.outputs.name', rust_cache['with']['save-if'])
        self.assertNotIn('Configure Windows fast linker (lld-link)', names)
        self.assertIn('Configure Linux fast linker (lld)', names)
        build_step = next(s for s in steps if s.get('name') == 'Build and export the verified native runtime')
        self.assertIn('--reusable-archive qa-build-output/reusable-runtime/reusable.tar.gz', build_step['run'])
        runtime_upload = next(s for s in steps if s.get('name') == 'Upload native runtime once per build')
        self.assertNotIn('continue-on-error', runtime_upload)
        self.assertEqual(runtime_upload['with']['if-no-files-found'], 'error')
        diagnostics = next(s for s in steps if s.get('name') == 'Retain native build diagnostics')
        self.assertIs(diagnostics['continue-on-error'], True)
        for contract_name in (
            'Windows native session cleanup contracts',
            'Windows atomic file replacement contracts',
            'Windows backup journal reader contracts',
            'Windows file observation contracts',
            'Windows capture helper contracts',
        ):
            step = next(s for s in steps if s.get('name') == contract_name)
            self.assertIn("inputs.operation == 'contracts'", step['if'])
            self.assertNotIn("inputs.operation == 'build'", step['if'])
        session = next(s for s in steps if s.get('name') == 'Windows native session cleanup contracts')
        self.assertIn("runner.os == 'Windows'", session['if'])
        self.assertIn('QA_WINDOWS_CONSOLE_E2E=1', session['run'])
        self.assertIn('test_background_job', session['run'].split())
        rust_contracts = next(s for s in steps if s.get('name') == 'Native Rust contracts')
        self.assertIn("runner.os == 'Linux'", rust_contracts['if'])
        sherpa_cache = next(s for s in steps if s.get('name') == 'Sherpa-ONNX prebuilt cache')
        self.assertEqual(sherpa_cache['with']['path'], 'src-tauri/target/qa-ui-auto/sherpa-onnx-prebuilt')
        sherpa_refresh = next(s for s in steps if s.get('name') == 'Ensure Sherpa-ONNX build state and runtime DLLs')
        self.assertIn('scripts/refresh-sherpa-onnx-cache.mjs', sherpa_refresh['run'])
        self.assertIn('cargo clean --manifest-path src-tauri/Cargo.toml --package sherpa-onnx-sys', sherpa_refresh['run'])
        helper_contracts = next(s for s in steps if s.get('name') == 'Windows capture helper contracts')
        self.assertIn("'-p', 'taomni-sockscap-tools'", helper_contracts['run'])
        self.assertNotIn('pnpm build:mobile', helper_contracts['run'])

    @unittest.skipUnless(os.name == 'posix' and shutil.which('bash'), 'POSIX shell contract')
    def test_rust_contracts_use_one_root_binary_with_all_selected_filters(self):
        script = ROOT / '.agents/skills/qa-ui-auto/scripts/ci_rust_contracts.sh'
        for rdp, dual in [(True, True), (True, False), (False, True), (False, False)]:
            with self.subTest(rdp=rdp, dual=dual), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp); (root / 'src-tauri').mkdir()
                log = root / 'commands.jsonl'
                for name in ('cargo', 'pnpm'):
                    tool = root / name
                    tool.write_text('#!/usr/bin/env python3\nimport json, os, sys\n'
                                    'with open(os.environ["COMMAND_LOG"], "a") as f:\n'
                                    ' f.write(json.dumps(sys.argv) + "\\n")\n')
                    tool.chmod(0o755)
                env = dict(os.environ, PATH=str(root) + os.pathsep + os.environ['PATH'],
                           COMMAND_LOG=str(log), QA_RDP_CONTRACTS=str(rdp).lower(),
                           QA_DUAL_CONTRACTS=str(dual).lower(), QA_RELEASE='true')
                subprocess.run(['bash', str(script)], cwd=root, env=env, check=True, capture_output=True)
                commands = [json.loads(line)[1:] for line in log.read_text().splitlines()] if log.exists() else []
                if not rdp and not dual:
                    self.assertFalse(commands)
                    continue
                root_tests = [c for c in commands if '--lib' in c and '-p' not in c]
                self.assertEqual(len(root_tests), 1)
                expected = ['lsp::tests::workspace_watch_lifetime', 'commands::workspace_reads::tests',
                    'workspace::tests::text_and_encoding', 'workspace::tests::encoding_matrix',
                    'plugin::migration::', 'deepseek_app::'] + (['rdp::'] if rdp else []) + (['capture::', 'screenshot::', 'mfa::'] if dual else [])
                self.assertEqual(root_tests[0], ['test', '--locked', '--release', '--lib', '--', *expected])
                self.assertEqual(any('rdp-probe' in c for c in commands), rdp)
                self.assertEqual(any('profile_photo_encoder_costs' in c for c in commands), rdp)
        script_text = script.read_text(encoding='utf-8')
        self.assertNotIn('CARGO_PROFILE_RELEASE_INCREMENTAL=true', script_text)
        self.assertNotIn('CARGO_PROFILE_RELEASE_CODEGEN_UNITS', script_text)

    def test_release_build_qa_keeps_default_codegen_units_in_build_inputs(self):
        from unittest.mock import patch
        import native_build
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            binary = root / 'src-tauri/target/qa-ui-auto/release' / ('taomni.exe' if os.name == 'nt' else 'taomni')
            def fake_run(cmd, cwd, env, check, **options):
                self.assertEqual(options, native_build.logged_console_kwargs())
                self.assertIsNone(env.get('CARGO_PROFILE_RELEASE_CODEGEN_UNITS'))
                binary.parent.mkdir(parents=True, exist_ok=True)
                binary.write_bytes(b'release-qa-binary')
                if '--bin' in cmd:
                    name = cmd[cmd.index('--bin') + 1]
                    binary.with_name(name + binary.suffix).write_bytes(b'qa-platform-helper')
            clean_env = {k: v for k, v in os.environ.items() if k != 'CARGO_PROFILE_RELEASE_CODEGEN_UNITS'}
            with patch.dict(os.environ, clean_env, clear=True), \
                 patch.object(native_build, 'ROOT', root), \
                 patch.object(native_build.shutil, 'which', return_value='pnpm'), \
                 patch.object(native_build, 'ensure_linux_link_deps'), \
                 patch.object(native_build, 'source_identity', return_value='src-sha'), \
                 patch.object(native_build, 'recipe_identity', return_value='rec-sha'), \
                 patch.object(native_build.subprocess, 'check_output', return_value='1.0.0\n'), \
                 patch.object(native_build.subprocess, 'run', side_effect=fake_run):
                built = native_build.build_qa(release=True, force=True)
                self.assertEqual(built, binary)
                check = native_build.check_build(release=True)
                self.assertTrue(check['reusable'], check)


class NightlyAndCachePipelineTests(unittest.TestCase):
    def setUp(self):
        self.platforms = yaml.safe_load((ROOT / '.github/workflows/qa-ui-auto-platforms.yml').read_text())
        self.entry = yaml.safe_load((ROOT / '.github/workflows/qa-ui-auto-entry.yml').read_text())

    def step(self, workflow, name):
        return next(step for step in workflow['jobs']['entry']['steps'] if step.get('name') == name)

    def test_schedule_policy_and_capacity_gate_are_wired(self):
        # 17:00 UTC Thu/Fri/Sat = 01:00 Beijing Fri/Sat/Sun (cron is UTC).
        triggers = self.platforms.get(True) or self.platforms.get('on') or {}
        self.assertEqual(triggers.get('schedule'), [{'cron': '0 17 * * 4,5,6'}])
        plan_job = self.platforms['jobs']['plan']
        gate = next(step for step in plan_job['steps']
                    if step.get('name') == 'Wait for earlier QA platform runs')
        self.assertIn("github.event_name == 'schedule'", gate['if'])
        self.assertIn('qa_capacity_gate.py', gate['run'])
        names = [step.get('name') for step in plan_job['steps']]
        self.assertLess(names.index('Allocate invocation identity'), names.index('Wait for earlier QA platform runs'))
        self.assertTrue(any(str(step.get('uses', '')).startswith('actions/checkout@')
                            for step in plan_job['steps'][:names.index('Wait for earlier QA platform runs')]))
        self.assertEqual(gate['env']['QA_GATE_MAX_WAIT_SECONDS'], '1200')
        plan = next(step for step in plan_job['steps'] if step.get('id') == 'plan')
        self.assertIn("github.event_name == 'schedule'", plan['env']['QA_NIGHTLY_POLICY'])
        self.assertIn('inputs.nightly_policy', plan['env']['QA_NIGHTLY_POLICY'])
        self.assertEqual(plan['env']['QA_NIGHT_LABEL'], '${{ inputs.night_label }}')
        outputs = plan_job['outputs']
        self.assertEqual(outputs['macos_browser_matrix'],
                         '${{ steps.lanes.outputs.macos_browser_pairs || steps.plan.outputs.macos_browser_matrix }}')
        self.assertEqual(outputs['has_macos_browser'], '${{ steps.plan.outputs.has_macos_browser }}')

    def test_macos_browser_shards_are_scheduled_separately_with_a_smaller_cap(self):
        jobs = self.platforms['jobs']
        browser = jobs['execute-browser']['with']
        self.assertEqual(browser['matrix'], '${{ needs.plan.outputs.browser_matrix }}')
        macos = jobs['execute-macos-browser']
        self.assertIn('packages-macos-shared', macos['needs'])
        self.assertIn('packages-macos-independent', macos['needs'])
        self.assertIn('!cancelled()', macos['if'])
        self.assertNotIn('packages-macos-shared.result', macos['if'])
        self.assertNotIn('packages-macos-shared', jobs['execute-browser']['needs'])
        self.assertEqual(macos['with']['max_parallel'], "${{ needs.plan.outputs.macos_batch != '' && 2 || contains(needs.plan.outputs.macos_native_matrix, 'signed-') && 1 || 3 }}")
        self.assertEqual(macos['with']['matrix'], '${{ needs.plan.outputs.macos_browser_matrix }}')
        self.assertIn("needs.plan.outputs.has_macos_browser == 'true'", macos['if'])
        self.assertIn('taoffice-visio-browser-frontend', macos['needs'])
        self.assertIn("needs.taoffice-visio-browser-frontend.result == 'success'", macos['if'])
        for browser_job in (jobs['execute-browser'], macos):
            self.assertIn('taoffice-image-browser-frontend', browser_job['needs'])
            self.assertIn("needs.taoffice-image-browser-frontend.result == 'success'", browser_job['if'])
        self.assertIn('execute-macos-browser', jobs['summarize']['needs'])
        independent = jobs['packages-macos-independent']
        self.assertEqual(independent['needs'], ['plan', 'macos-exports', 'packages-macos-shared'])
        self.assertIn('!cancelled()', independent['if'])
        self.assertNotIn('needs.packages-macos-shared.result', independent['if'])
        self.assertIn('macos-hosts', macos['needs'])
        self.assertIn("needs.plan.outputs.macos_native_browser != 'true' || needs.macos-hosts.outputs.runtime_ready != 'true'", macos["if"])
        self.assertEqual(jobs['plan']['outputs']['macos_native_browser'], '${{ steps.lanes.outputs.macos_native_browser }}')
        self.assertEqual(jobs['execute-macos-native-extra']['with']['max_parallel'],
                         "${{ needs.plan.outputs.macos_native_browser == 'true' && 2 || 1 }}")

    def test_craft_browser_shards_use_the_prebuilt_wasm_frontends(self):
        jobs = self.platforms['jobs']
        action = './.github/actions/qa-browser-previews'
        preview = next(s for s in self.entry['jobs']['entry']['steps'] if s.get('uses') == action)
        self.assertEqual(preview['if'], "inputs.operation == 'run' && matrix.mode == 'browser'")
        self.assertEqual(preview['with']['capabilities'], '${{ toJSON(matrix.capabilities) }}')
        steps = yaml.safe_load((ROOT / action / 'action.yml').read_text())['runs']['steps']
        for module in ('taoffice-pdf', 'taoffice-excel', 'taoffice-word', 'taoffice-ppt'):
            with self.subTest(module=module):
                producer_id = f'{module}-browser-frontend'
                producer = jobs[producer_id]
                self.assertEqual(producer['uses'], './.github/workflows/build-vnc-frontend.yml')
                self.assertEqual(producer['with']['source'], '${{ needs.plan.outputs.head }}')
                self.assertEqual(producer['with']['module'], module)
                self.assertIn(producer_id, jobs['summarize']['needs'])
                for job_id in ('execute-browser', 'execute-macos-browser'):
                    self.assertIn(producer_id, jobs[job_id]['needs'])
                    self.assertIn(f"needs.{producer_id}.result == 'success'", jobs[job_id]['if'])
                download = next(step for step in steps
                                if step.get('with', {}).get('name') == module + '-browser-${{ inputs.artifact_key }}')
                self.assertEqual(download['uses'], './.github/actions/qa-download-artifact')
            self.assertIn(f"contains(fromJSON(inputs.capabilities), '{module}')", download['if'])
            self.assertEqual(download['with']['path'], '${{ inputs.root }}/' + f'src-tauri/plugins/{module}/dist/frontend')

    def test_trusted_default_branch_cargo_lookup_precedes_a_cold_build(self):
        steps = self.entry['jobs']['entry']['steps']
        key = self.step(self.entry, 'Cargo dependency archive key')
        self.assertNotIn('QA_BRANCH_ARTIFACTS', key['if'])
        branch = self.step(self.entry, 'Find retained Cargo dependencies on the dispatch branch')
        self.assertIn("env.QA_BRANCH_ARTIFACTS == 'true'", branch['if'])
        trusted = self.step(self.entry, 'Find trusted Cargo dependencies on the default branch')
        self.assertEqual(trusted['with']['trusted'], 'true')
        self.assertEqual(trusted['with']['default-branch'], '${{ env.QA_DEFAULT_BRANCH }}')
        self.assertIn("steps.branch-cargo.outputs.run-id == ''", trusted['if'])
        self.assertIn("env.QA_TRUSTED_CACHE == 'true'", trusted['if'])
        self.assertIn("inputs.trusted_cache != 'false'", self.entry['jobs']['entry']['env']['QA_TRUSTED_CACHE'])
        self.assertIn('trusted_cache:', (ROOT / '.github/workflows/qa-ui-auto-platforms.yml').read_text())
        download = self.step(self.entry, 'Retrieve the trusted Cargo dependencies')
        self.assertEqual(download['with']['run-id'], '${{ steps.trusted-cargo.outputs.run-id }}')
        restore = self.step(self.entry, 'Restore Cargo dependencies')
        self.assertIn('steps.branch-cargo-download.outcome', restore['if'])
        self.assertIn('steps.trusted-cargo-download.outcome', restore['if'])
        pack = self.step(self.entry, 'Package Cargo dependencies')
        self.assertIn("steps.trusted-cargo.outputs.run-id == ''", pack['if'])
        upload = next(step for step in steps if step.get('name') == 'Retain Cargo dependencies')
        self.assertEqual(upload['with']['retention-days'], 7)
        entry_env = self.entry['jobs']['entry']['env']
        self.assertEqual(entry_env['QA_DEFAULT_BRANCH'], '${{ github.event.repository.default_branch }}')

    def test_java_jobs_get_job_wide_maven_transfer_retries(self):
        env = self.entry['jobs']['entry']['env']
        self.assertIn("contains(matrix.capabilities, 'java')", env['MAVEN_OPTS'])
        self.assertIn('maven.wagon.http.retryHandler.count=5', env['MAVEN_OPTS'])
        self.assertIn('aether.connector.http.retryHandler.count=5', env['MAVEN_OPTS'])

    def test_vendor_cache_experiment_is_enabled_by_default_and_can_be_disabled(self):
        env = self.entry['jobs']['entry']['env']
        self.assertIn("inputs.vendor_cache != 'false'", env['QA_VENDOR_CACHE'])
        self.assertIn("inputs.operation == 'build'", env['QA_VENDOR_CACHE'])
        normalize = self.step(self.entry, 'Normalize vendored Cargo source mtimes')
        self.assertIn("env.QA_VENDOR_CACHE == '1'", normalize['if'])
        self.assertIn('ci_cargo_artifact.py normalize', normalize['run'])
        calls = {name: self.platforms['jobs'][name]['with'] for name in
                 ('build-linux', 'build-windows', 'build-macos', 'native-contracts')}
        for name, call in calls.items():
            self.assertEqual(call['vendor_cache'], '${{ inputs.vendor_cache }}', name)
        workflow_text = (ROOT / '.github/workflows/qa-ui-auto-platforms.yml').read_text()
        self.assertIn("vendor_cache: {type: string, default: 'true'}", workflow_text)

    def test_cold_runtime_experiment_preserves_cargo_and_invocation_evidence(self):
        option = self.platforms[True]["workflow_dispatch"]["inputs"]["vendor_cache"]
        self.assertEqual(option["default"], "true")
        self.assertIn("rebuild-runtime", option["description"])
        jobs = self.platforms["jobs"]
        hint = next(s for s in jobs["plan"]["steps"] if s.get("id") == "arm64-hint")
        self.assertIn("inputs.vendor_cache != 'rebuild-runtime'", hint["if"])
        for job in ("build-linux", "build-windows", "build-macos", "macos-hosts",
                    "execute-macos-native", "native-contracts"):
            self.assertEqual(jobs[job]["with"]["vendor_cache"], "${{ inputs.vendor_cache }}")
        entry = self.entry["jobs"]["entry"]
        self.assertIn("inputs.vendor_cache != 'false'", entry["env"]["QA_VENDOR_CACHE"])
        steps = {s["id"]: s for s in entry["steps"] if "id" in s}
        self.assertIn("inputs.vendor_cache != 'rebuild-runtime'", steps["reusable-key"]["if"])
        key = "steps.reusable-key.outputs.key != ''"
        for step in ("branch-runtime", "reusable-runtime-cache", "reusable-runtime", "publish-branch-runtime"):
            self.assertIn(key, steps[step]["if"])
        self.assertIn(key, self.step(self.entry, "Save the reusable runtime cache")["if"])
        self.assertIn("steps.branch-runtime.outputs.run-id != ''", steps["branch-runtime-download"]["if"])
        build = self.step(self.entry, "Build and export the verified native runtime")
        self.assertEqual(build["if"], "env.QA_DO_BUILD == 'true'")
        self.assertIn(key + " && '--reusable-archive qa-build-output/reusable-runtime/reusable.tar.gz' || ''", build["run"])
        self.assertIn("--archive qa-build-output/runtime.tar.gz", build["run"])
        self.assertEqual(steps["runtime-upload"]["if"], build["if"])
        for step in ("branch-cargo-key", "branch-cargo", "branch-cargo-restore", "runtime-upload"):
            self.assertNotIn("reusable-key", steps[step]["if"])
            self.assertNotIn("rebuild-runtime", steps[step]["if"])

    def test_independent_tool_contract_groups_run_after_a_prior_group_failure(self):
        jobs = yaml.safe_load((ROOT / '.github/workflows/qa-ui-auto-platforms.yml').read_text())['jobs']
        job = jobs['tool-contracts']
        self.assertEqual(job['if'], "inputs.scope != 'selected'")
        self.assertFalse(job.get('continue-on-error', False))
        steps = job['steps']
        deps = next(i for i, step in enumerate(steps) if step.get('id') == 'tool-deps')
        node = next(i for i, step in enumerate(steps) if step.get('id') == 'tool-node')
        self.assertLess(deps, node)
        python_gate = "${{ !cancelled() && steps.tool-deps.outcome == 'success' }}"
        node_gate = "${{ !cancelled() && steps.tool-node.outcome == 'success' }}"
        self.assertEqual(steps[node]['if'], python_gate)
        for index, step in enumerate(steps):
            command = step.get('run', '')
            if command.startswith('python -m unittest'):
                self.assertLess(deps, index)
                self.assertEqual(step['if'], python_gate)
                self.assertFalse(step.get('continue-on-error', False))
            elif command.startswith('node --test'):
                self.assertLess(node, index)
                self.assertEqual(step['if'], node_gate)
                self.assertFalse(step.get('continue-on-error', False))

    def test_module_frontend_and_playwright_builds_are_cached(self):
        frontend = yaml.safe_load((ROOT / '.github/workflows/build-vnc-frontend.yml').read_text())
        steps = frontend['jobs']['frontend']['steps']
        restore = next(step for step in steps if step.get('id') == 'frontend-cache')
        self.assertEqual(restore['uses'], 'actions/cache/restore@v4')
        self.assertEqual(restore['with']['path'], 'src-tauri/plugins/${{ inputs.module }}/dist/frontend')
        self.assertIn('steps.inputs.outputs.key', restore['with']['key'])
        build = next(step for step in steps if step.get('name') == 'Build the frontend bundle')
        self.assertIn("steps.verified-cache.outputs.reusable != 'true'", build['if'])
        verify = next(step for step in steps if step.get('id') == 'verified-cache')
        self.assertIn('scripts/stage-vnc-frontend.py --verify-cache', verify['run'])
        self.assertIn('reusable=false', verify['run'])
        bind = next(step for step in steps if step.get('name') == 'Bind frontend bytes to the selected source')
        self.assertNotIn('frontend-cache', str(bind.get('if', '')))
        self.assertIn('rm -f "src-tauri/plugins/$MODULE_SLUG/dist/frontend/receipt.json"', bind['run'])
        save = next(step for step in steps if step.get('name') == 'Save built module frontend')
        self.assertEqual(save['uses'], 'actions/cache/save@v4')
        runtime = yaml.safe_load((ROOT / '.github/actions/qa-runtime/action.yml').read_text())['runs']['steps']
        cache = next(step for step in runtime if step.get('id') == 'playwright-cache')
        self.assertEqual(cache['uses'], 'actions/cache@v4')
        install = next(step for step in runtime if step.get('name') == 'Install Playwright Chromium')
        self.assertIn('PLAYWRIGHT_BROWSERS_PATH', str(runtime))
        self.assertIn("steps.playwright-cache.outputs.cache-hit", install['run'])
        platforms = yaml.safe_load((ROOT / '.github/workflows/qa-ui-auto-platforms.yml').read_text())
        self.assertEqual(platforms[True]['workflow_dispatch']['inputs']['browser_workers']['default'], 2)
        self.assertNotIn('pull_request', platforms[True])
