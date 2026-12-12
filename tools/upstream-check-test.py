#!/usr/bin/env python3
"""Offline tests of source selection, ordered replay and fork reports."""

import hashlib
import io
import json
import runpy
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch


monitor = runpy.run_path(str(Path(__file__).with_name('upstream-check')))
state = monitor['check'].__globals__


def tree(content):
    return {'src/file': (False, content)}


class Monitor(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.work = Path(tmp.name)

    def test_highest_not_last_yanked_or_downgrade(self):
        releases = monitor['releases']
        spec = dict(crate='Xim', version='0.4.0-zed', sha256='pin')
        rows = [{'vers': v, 'cksum': 'pin', 'yanked': v == '0.5.0'}
                for v in ['0.4.0-zed', '0.5.0', '0.3.0']]
        with patch.dict(state, download=lambda url: '\n'.join(map(json.dumps, rows)).encode()):
            self.assertEqual(monitor['index_path']('Xim'), '3/x/xim')
            self.assertEqual(releases(spec)[1], [])
            for v in ['0.4.10', '0.4.10-rc.2', '0.4.9']:
                rows.append(dict(vers=v, cksum='hash', yanked=False))
            self.assertEqual(releases(spec)[1], ['0.4.10'])
            with self.assertRaisesRegex(ValueError, 'checksum'):
                releases(dict(spec, sha256='wrong'))

    def test_a_backport_is_visible_even_after_a_major_release(self):
        spec = dict(crate='lib', version='1.0.0', sha256='pin', required_major=1)
        rows = [dict(vers=v, cksum='pin', yanked=False) for v in ['1.0.0', '2.0.0', '1.0.1']]
        with patch.dict(state, download=lambda url: '\n'.join(map(json.dumps, rows)).encode()):
            self.assertEqual(monitor['releases'](spec)[1], ['2.0.0', '1.0.1'])

    def test_archive_requires_exact_bytes_and_never_extracts_to_disk(self):
        stream = io.BytesIO()
        with tarfile.open(fileobj=stream, mode='w:gz') as archive:
            info = tarfile.TarInfo('lib-1.0.0/src/file')
            info.size = 1
            archive.addfile(info, io.BytesIO(b'x'))
        data = stream.getvalue()
        with patch.dict(state, download=lambda url: data):
            self.assertEqual(monitor['crate_tree']('lib', '1.0.0', hashlib.sha256(data).hexdigest()), tree(b'x'))
            with self.assertRaisesRegex(ValueError, 'checksum'):
                monitor['crate_tree']('lib', '1.0.0', 'other')

    def test_three_way_replay(self):
        replay = monitor['replay']
        old = tree(b'old\nshared\nend\n')
        new = tree(b'new\nshared\nend\n')
        target = tree(b'old\nshared\nupstream\n')
        self.assertEqual(replay(old, new, target, self.work), '그대로 얹힘')
        self.assertEqual(target, tree(b'new\nshared\nupstream\n'))
        self.assertEqual(replay(old, new, target, self.work), '이미 반영')
        self.assertEqual(replay(old, new, tree(b'other\nshared\nend\n'), self.work), '충돌')
        self.assertEqual(replay(old, {}, target, self.work), '충돌')
        self.assertEqual(replay({}, new, {}, self.work), '그대로 얹힘')
        self.assertEqual(replay(old, {}, {}, self.work), '이미 반영')

    def test_commit_order_and_packaging(self):
        a, b, c = map(tree, [b'old', b'fix', b'formatted'])
        changes = [(dict(commit='a'), a, b), (dict(commit='b', packaging=True), b, c)]
        target = a.copy()
        line = monitor['check_target']({}, changes, target, '1.1.0', self.work)
        self.assertEqual(target, c)
        self.assertNotIn('제거 후보', line)
        line = monitor['check_target']({}, changes, b.copy(), '1.1.0', self.work)
        self.assertIn('a 이미 반영', line)
        self.assertIn('제거 후보', line)
        line = monitor['check_target'](dict(required_major=1), changes, b.copy(), '2.0.0', self.work)
        self.assertIn('1.x에서는 아직 필요', line)
        self.assertNotIn('제거 후보', line)

    def test_history_starts_at_import_and_follows_edits_without_changing_record(self):
        git = monitor['git']
        git(self.work, 'init', '-q')
        folder = self.work / 'vendor/lib'
        folder.mkdir(parents=True)
        def commit(title):
            git(self.work, 'add', '.')
            git(self.work, '-c', 'user.name=test', '-c', 'user.email=test@example.org', 'commit', '-qm', title)
            return git(self.work, 'rev-parse', 'HEAD').decode().strip()

        manifest = folder / 'Cargo.toml'
        manifest.write_text('[package]\nversion="0.1.0"')
        commit('older package')
        manifest.write_text('[package]\nversion="1.0.0"')
        original = {'Cargo.toml': (False, manifest.read_bytes())}
        (folder / 'lib').write_text('one')
        first = commit('import')
        pin = folder / 'UPSTREAM.toml'
        pin.write_text('crate="lib"\nversion="1.0.0"\nwhy="native edit"')
        commit('document the fork')
        (folder / 'lib').write_text('two')
        middle = commit('second change')
        (folder / 'lib').write_text('three')
        last = commit('third change')
        records = {}
        with patch.dict(state, releases=lambda spec: ('1.0.0', [], lambda tag: original)):
            line = monitor['check']('lib', monitor['record'](folder), self.work, self.work, records)
        self.assertIn('그대로', line)
        self.assertEqual([(c['commit'], c['why']) for c in records['lib']['change']],
                         [(first, 'import'), (middle, 'second change'), (last, 'third change')])
        pin.write_text('crate="lib"\nversion="2.0.0"\nwhy="native edit"')
        new = commit('rebase on 2')
        changes = list(monitor['lineage'](self.work, 'vendor/lib', monitor['record'](folder), original))
        self.assertEqual([c['commit'] for c, _, _ in changes], [new])

    def test_no_local_delta_means_remove_even_with_unchanged_upstream(self):
        source = lambda spec: ('1.0.0', [], lambda tag: tree(b'original'))
        with patch.dict(state, releases=source, lineage=lambda *args: []):
            self.assertIn('제거 후보', monitor['check']('lib', dict(crate='lib'), self.work, self.work, {}))

    def test_git_default_head_and_subtree(self):
        git = monitor['git']
        upstream = self.work / 'upstream'
        upstream.mkdir()
        git(upstream, 'init', '-q', '-b', 'trunk')
        file = upstream / 'sub/src/file'
        file.parent.mkdir(parents=True)
        commits = []
        for content in ['base', 'tip']:
            file.write_text(content)
            git(upstream, 'add', '.')
            git(upstream, '-c', 'user.name=test', '-c', 'user.email=test@example.org', 'commit', '-qm', content)
            commits.append(git(upstream, 'rev-parse', 'HEAD').decode().strip())
        repo = self.work / 'repo'
        repo.mkdir()
        spec = dict(git=str(upstream), path='sub', rev=commits[0])
        base, targets, source = monitor['revisions'](spec, repo)
        self.assertEqual(targets, commits[1:])
        self.assertEqual(source(base), tree(b'base'))
        self.assertEqual(source(targets[0]), tree(b'tip'))
        conflict = monitor['replay'](source(base), tree(b'local'), source(targets[0]), repo)
        self.assertEqual(conflict, '충돌')

    def test_missing_record_or_unreachable_git_does_not_hide_siblings(self):
        vendor = self.work / 'vendor'
        vendor.mkdir()
        for name in ('missing', 'git', 'crate'):
            (vendor / name).mkdir()
        monitor['git'](self.work, 'init', '-q')
        (vendor / 'git/UPSTREAM.toml').write_text('git="other"\nwhy="local fix"')
        (vendor / 'crate/UPSTREAM.toml').write_text('crate="lib"\nwhy="local fix"')
        def compare(name, *args):
            if name == 'git':
                raise OSError('offline')
            return '그대로'
        with patch.dict(state, check=compare):
            lines = monitor['report'](vendor, self.work, {})
        self.assertIn('기록 오류', lines['missing'])
        self.assertIn('offline', lines['git'])
        self.assertEqual(lines['crate'], '그대로')


if __name__ == '__main__':
    unittest.main()
