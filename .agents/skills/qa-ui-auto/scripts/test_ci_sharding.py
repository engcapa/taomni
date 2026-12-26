import copy
import unittest
from types import SimpleNamespace

from qa_ui_auto.ci_sharding import schedule, validate_partition


def cases(ids, fixtures=None):
    return {cid: SimpleNamespace(id=cid, fixtures=(fixtures or {}).get(cid, []), steps=[], tags=[]) for cid in ids}


def entry(ids, mode='native', platform='windows'):
    return dict(id=f'{platform}-{mode}', platform_key=platform, platform=platform,
                mode=mode, selected_ids=ids, case_digests={cid: cid for cid in ids},
                capabilities=['release'] if mode == 'native' else [], cache_key=platform,
                runner='windows-2025', arch='X64', linux_profile='', linux_wrapper='',
                desktop={}, rdp_unit_contracts=False)


class ShardingTests(unittest.TestCase):
    def test_selected_signed_mail_has_its_own_build_and_retains_legacy_crash_case(self):
        ids = ['attachment-crash', 'prepare', 'signed-mail']
        base = entry(ids)
        base['capabilities'] += ['signed-mail', 'legacy-mail-imap']
        fixtures = {'attachment-crash': ['file_open_mail'], 'signed-mail': ['module_signed_mail_archive']}
        shards, groups, builds = schedule(
            [base], cases(ids, fixtures), {'signed-mail': ['prepare']},
            scope='selected', shards='1', costs={},
        )
        legacy, signed = shards
        self.assertEqual(legacy['selected_ids'], ['attachment-crash'])
        self.assertEqual(signed['selected_ids'], ['prepare', 'signed-mail'])
        self.assertNotEqual(legacy['build_id'], signed['build_id'])
        self.assertIn('legacy-mail-imap', builds[0]['capabilities'])
        self.assertIn('signed-mail', builds[1]['capabilities'])
        self.assertNotIn('legacy-mail-imap', builds[1]['capabilities'])
        validate_partition(groups, shards)

    def test_linux_profiles_share_release_baseline_and_keep_execution_identity(self):
        from qa_ui_auto.linux_profiles import LINUX_PROFILES
        entries = []
        for name, profile in LINUX_PROFILES.items():
            item = entry(['A', 'B'], platform='linux')
            item.update(id=name, runner=profile.runner, linux_profile=name,
                        cache_key=name, desktop=profile.identity(name), capabilities=[])
            entries.append(item)
        entries[-1]['capabilities'] = ['release']
        entries[-1]['rdp_unit_contracts'] = True
        shards, groups, builds = schedule(
            entries, cases(['A', 'B']), {}, scope='selected',
            costs={e['id']: {'A': 120, 'B': 120} for e in entries},
        )
        self.assertEqual(len(shards), 8)
        self.assertEqual(len(builds), 1)
        build = builds[0]
        self.assertEqual(build['runner'], 'ubuntu-22.04')
        self.assertEqual(build['profile'], 'release')
        self.assertTrue(build['rdp_unit_contracts'])
        for shard in shards:
            self.assertEqual(shard['build_id'], build['id'])
            self.assertIn('release', shard['capabilities'])
            self.assertEqual(shard['desktop'], LINUX_PROFILES[shard['linux_profile']].identity(shard['linux_profile']))
            self.assertEqual(shard['runner'], LINUX_PROFILES[shard['linux_profile']].runner)
        validate_partition(groups, shards)

    def test_selected_native_fans_out_on_every_platform_without_splitting_dependency(self):
        for platform in ('linux', 'windows', 'macos'):
            base = entry(['A', 'B', 'C', 'D'], platform=platform)
            shards, groups, builds = schedule(
                [base], cases(base['selected_ids']), {'B': ['A']}, scope='selected',
                costs={base['id']: {cid: 120 for cid in base['selected_ids']}},
            )
            # macOS keeps two release shards in selected scope so the
            # combined build + test job count fits the macOS concurrency cap.
            self.assertEqual(len(shards), 2 if platform == 'macos' else 3)
            self.assertEqual(len(builds), 1)
            self.assertTrue(all(s['workers'] == 1 for s in shards))
            dependent = next(s for s in shards if 'B' in s['selected_ids'])
            self.assertEqual(dependent['selected_ids'], ['A', 'B'])
            self.assertEqual(len({s['build_id'] for s in shards}), 1)
            validate_partition(groups, shards)

    def test_short_selected_native_avoids_multi_vm_fanout(self):
        ids = ['A', 'B', 'C', 'D']
        base = entry(ids, platform='linux')
        short_shards, _, _ = schedule([base], cases(ids), {}, scope='selected',
                                      costs={base['id']: {cid: 30 for cid in ids}})
        self.assertEqual(len(short_shards), 1)
        self.assertEqual(short_shards[0]['selected_ids'], ids)
        long_shards, _, _ = schedule([base], cases(ids), {}, scope='selected',
                                     costs={base['id']: {cid: 120 for cid in ids}})
        self.assertEqual(len(long_shards), 3)

    def test_browser_shared_cases_do_not_serialize_independent_cases(self):
        ids = ['A', 'B', 'C', 'D', 'E']
        shards, _, builds = schedule([entry(ids, 'browser')], cases(ids, {'A':['ssh_required'], 'B':['vnc_required'], 'C':['ssh_posix_required']}), {}, scope='selected', costs={})
        self.assertEqual(len(shards), 2)
        self.assertFalse(builds)
        self.assertEqual({tuple(s['selected_ids']): s['workers'] for s in shards}, {('A','B','C'): 1, ('D','E'): 2})

    def test_single_case_keeps_one_runner_and_dependency_only_selection_keeps_order(self):
        for ids, deps in [(['A'], {}), (['A','B'], {'B':['A']})]:
            shards, _, _ = schedule([entry(ids)], cases(ids), deps, scope='selected', costs={})
            self.assertEqual(len(shards), 1)
            self.assertEqual(shards[0]['selected_ids'], ids)

    def test_explicit_one_disables_fanout_even_for_mixed_browser(self):
        ids = ['A','B']
        shards, _, _ = schedule([entry(ids, 'browser')], cases(ids, {'A':['ssh_required']}), {}, scope='selected', shards='1', costs={})
        self.assertEqual(len(shards), 1)
        self.assertEqual(shards[0]['workers'], 1)

    def test_weighted_balance_and_exact_once_cover(self):
        ids = ['A','B','C','D']
        base = entry(ids)
        shards, groups, _ = schedule([base], cases(ids), {}, scope='all', shards='2', costs={base['id']:dict(zip(ids,[100,90,10,5]))})
        self.assertEqual(sorted(s['estimated_seconds'] for s in shards), [100,105])
        broken = copy.deepcopy(shards); broken[0]['selected_ids'].append('A')
        with self.assertRaisesRegex(ValueError, 'duplicate'):
            validate_partition(groups, broken)
        broken = copy.deepcopy(shards); broken.pop()
        with self.assertRaisesRegex(ValueError, 'missing'):
            validate_partition(groups, broken)

    def test_dual_desktop_shares_profile_build_but_not_execution_group(self):
        base = entry(['A']); dual = entry(['B'])
        dual.update(id='windows-native-dual', capabilities=['dual-display'])
        shards, groups, builds = schedule([base, dual], cases(['A','B']), {}, scope='selected', costs={})
        self.assertEqual(len(groups), 2)
        self.assertEqual(len(builds), 1)
        self.assertTrue(all('release' in s['capabilities'] for s in shards))

    def test_invalid_limits_and_missing_prerequisite_rejected(self):
        for shards in ('0','9','no'):
            with self.assertRaises(ValueError):
                schedule([entry(['A'])], cases(['A']), {}, scope='all', shards=shards)
        with self.assertRaisesRegex(ValueError, 'prerequisite'):
            schedule([entry(['A'])], cases(['A']), {'A':['B']}, scope='all', costs={})

    def test_browser_auto_uses_weighted_wall_budget_and_platform_caps(self):
        ids = [f'C{i}' for i in range(12)]
        weights = {cid: 240 for cid in ids}
        base = entry(ids, 'browser', platform='windows')
        # 12 cases x 240 s = 2880 s; three workers and a 900 s target produce
        # two parallel shards with workers clamped to the assigned case count.
        shards, groups, _ = schedule([base], cases(ids), {}, scope='selected',
                                     browser_workers=3, costs={base['id']: weights})
        self.assertEqual(len(shards), 2)
        self.assertTrue(all(s['workers'] == 3 for s in shards))
        self.assertEqual(sum(len(s['selected_ids']) for s in shards), 12)
        validate_partition(groups, shards)
        heavy = entry(ids, 'browser', platform='windows')
        heavy_shards, heavy_groups, _ = schedule([heavy], cases(ids), {}, scope='selected',
                                                 browser_workers=3, costs={heavy['id']: {cid: 1200 for cid in ids}})
        self.assertEqual(len(heavy_shards), 3)
        validate_partition(heavy_groups, heavy_shards)
        mac = entry(ids, 'browser', platform='macos')
        mac_shards, mac_groups, _ = schedule([mac], cases(ids), {}, scope='selected',
                                             browser_workers=3, costs={mac['id']: {cid: 1200 for cid in ids}})
        self.assertEqual(len(mac_shards), 2)
        validate_partition(mac_groups, mac_shards)

    def test_browser_weight_fallback_uses_median_of_selected_known_costs(self):
        ids = ['A', 'B', 'C']
        base = entry(ids, 'browser', platform='linux')
        # A and B are known at 10 s and 1000 s; C falls back to their median
        # (505 s) instead of the old fixed 15 s default.
        shards, _, _ = schedule([base], cases(ids), {}, scope='all', browser_workers=1,
                                costs={base['id']: {'A': 10, 'B': 1000}})
        self.assertAlmostEqual(sum(s['estimated_seconds'] for s in shards), 1515.0)
        self.assertEqual(len(shards), 2)

    def test_native_auto_respects_macos_selected_cap(self):
        ids = [f'N{i}' for i in range(8)]
        base = entry(ids)
        shards, groups, _ = schedule([base], cases(ids), {}, scope='selected',
                                     costs={base['id']: {cid: 600 for cid in ids}})
        self.assertEqual(len(shards), 4)
        mac = entry(ids, platform='macos')
        mac_shards, mac_groups, _ = schedule([mac], cases(ids), {}, scope='selected',
                                             costs={mac['id']: {cid: 600 for cid in ids}})
        self.assertEqual(len(mac_shards), 2)
        validate_partition(groups, shards)
        validate_partition(mac_groups, mac_shards)

    def test_weight_fallback_never_drops_below_mode_baseline(self):
        ids = ['A', 'B', 'C']
        base = entry(ids, 'native', platform='macos')
        shards, _, _ = schedule([base], cases(ids), {}, scope='selected',
                                costs={base['id']: {'A': 1, 'B': 2}})
        self.assertAlmostEqual(sum(s['estimated_seconds'] for s in shards), 33.0)

    def test_heavy_mixed_browser_buckets_and_explicit_shard_limits(self):
        ids = ["ssh", "vnc", "prepare", "dependent", "independent", "other"]
        by_id = cases(ids, {"ssh": ["ssh_required"], "vnc": ["vnc_required"]})
        base = entry(ids, "browser")
        for count, expected in [("auto", 3), ("1", 1), ("2", 2), ("8", 5)]:
            shards, groups, _ = schedule([base], by_id, {"dependent": ["prepare"]}, scope="all",
                                         browser_workers=4, shards=count,
                                         costs={base["id"]: dict.fromkeys(ids, 4000)})
            self.assertEqual(len(shards), expected)
            validate_partition(groups, shards)
            for item in shards:
                assigned = item["selected_ids"]
                self.assertEqual("prepare" in assigned, "dependent" in assigned)
                if "prepare" in assigned:
                    self.assertLess(assigned.index("prepare"), assigned.index("dependent"))
                if set(assigned).intersection(ids[:4]):
                    self.assertEqual(item["workers"], 1)
                else:
                    self.assertEqual(item["workers"], len(assigned))

    def test_probe_is_required_by_shared_build_even_for_only_one_rdp_shard(self):
        from native_build import module_build_options, recipe_identity
        ids = ["plain", "probe"]
        shards, _, builds = schedule([entry(ids)], cases(ids, {"probe": ["rdp_server_required"]}),
                                     {}, scope="all", shards="2", costs={})
        self.assertEqual(len(builds), 1)
        self.assertEqual({s["build_id"] for s in shards}, {builds[0]["id"]})
        self.assertEqual(sum("rdp" in s["capabilities"] for s in shards), 1)
        with_probe = module_build_options(builds[0]["capabilities"])
        self.assertTrue(with_probe["rdp_probe"])
        self.assertNotEqual(recipe_identity(**with_probe), recipe_identity(**module_build_options([])))
