"""Keep the candidate catalog rehearsal confined to read-only release access."""
from pathlib import Path
import unittest


WORKFLOW = Path(__file__).resolve().parents[1] / 'workflows/qa-release-candidate.yml'


class CandidateRehearsalBoundary(unittest.TestCase):
    def setUp(self):
        self.source = WORKFLOW.read_text(encoding='utf-8')

    def test_release_access_is_read_only(self):
        self.assertIn('  contents: read\n  actions: read\n', self.source)
        for mutation in ('contents: write', 'actions: write', 'gh release ',
                         'git push', '--method POST', '--method PATCH', '--method DELETE'):
            self.assertNotIn(mutation, self.source)

    def test_signing_follows_source_payload_and_roster_verification(self):
        commands = [
            'node .github/scripts/candidate_rehearsal.mjs select release-candidate',
            'node scripts/verify-release-candidate.mjs verify release-candidate',
            '--verify-catalog-signature carried-module-catalog',
            '--verify-release-roster module-assets carried-module-catalog',
            '--sign-catalog module-assets',
            '--verify-catalog module-assets',
        ]
        offsets = [self.source.index(command) for command in commands]
        self.assertEqual(offsets, sorted(offsets))
        self.assertEqual(self.source.count('secrets.TAURI_SIGNING_PRIVATE_KEY }}'), 1)

    def test_original_receipts_and_both_catalogs_are_retained_on_failure(self):
        retained = self.source.split('name: Retain the signed candidate', 1)[1]
        for expected in ('if: always()', 'release-candidate/', 'module-assets/modules.json*',
                         'module-assets/SHA256SUMS', 'carried-module-catalog/modules.json*'):
            self.assertIn(expected, retained)

    def test_existing_modular_gate_entry_invokes_the_reusable_rehearsal(self):
        self.assertIn('  workflow_call:\n', self.source)
        gate = WORKFLOW.with_name('qa-modular-gates.yml').read_text(encoding='utf-8')
        invocation = gate.split('  candidate-catalog:\n', 1)[1].split('  core-inventory:\n', 1)[0]
        for boundary in ("inputs.suite == 'release'", "inputs.package_run != ''",
                         "inputs.candidate_modules != ''", 'needs: dispatch',
                         'uses: ./.github/workflows/qa-release-candidate.yml',
                         'head: ${{ needs.dispatch.outputs.head }}',
                         'modules: ${{ inputs.candidate_modules }}'):
            self.assertIn(boundary, invocation)


if __name__ == '__main__':
    unittest.main()
