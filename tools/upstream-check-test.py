#!/usr/bin/env python3
"""Offline tests of source selection, stated changes and how they lie on a newer upstream."""

import contextlib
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
            self.assertEqual(releases(dict(spec, version='0.3.0'))[1], [])
            for v in ['0.4.10', '0.4.10-rc.2', '0.4.9']:
                rows.append(dict(vers=v, cksum='hash', yanked=False))
            self.assertEqual(releases(spec)[1], ['0.4.10'])
            with self.assertRaisesRegex(ValueError, 'checksum'):
                releases(dict(spec, sha256='wrong'))

    def test_a_backport_on_the_line_is_visible_beside_a_newer_one(self):
        spec = dict(crate='lib', version='0.39.0', sha256='pin', line='0.39')
        rows = [dict(vers=v, cksum='pin', yanked=False) for v in ['0.39.0', '0.40.0', '0.39.1', '0.3.99']]
        with patch.dict(state, download=lambda url: '\n'.join(map(json.dumps, rows)).encode()):
            self.assertEqual(monitor['releases'](spec)[1], ['0.40.0', '0.39.1'])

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

    def test_a_change_lies_clean_conflicts_or_is_upstream(self):
        def lies(before, after, target):
            files = before.keys() | after.keys()
            return monitor['lies'](files, before, after, target, self.work)
        old = tree(b'old\nshared\nend\n')
        new = tree(b'new\nshared\nend\n')
        self.assertEqual(lies(old, new, tree(b'old\nshared\nupstream\n')), '그대로 얹힘')
        self.assertEqual(lies(old, new, tree(b'new\nshared\nupstream\n')), '이미 반영')
        self.assertEqual(lies(old, new, tree(b'other\nshared\nend\n')), '충돌 src/file')
        self.assertEqual(lies(old, {}, tree(b'other\nshared\nend\n')), '충돌 src/file')
        self.assertEqual(lies({}, new, {}), '그대로 얹힘')
        self.assertEqual(lies(old, {}, {}), '이미 반영')

    def test_each_stated_change_is_tried_on_its_own(self):
        original = {'a': (False, b'a'), 'b': (False, b'b')}
        ours = {'a': (False, b'ours'), 'b': (False, b'fixed')}
        changes = [('Kept', {'a'}, ''), ('Taken', {'b'}, '')]
        def line(spec, target, tag):
            return monitor['check_target'](spec, changes, original, ours, target, tag, self.work)
        self.assertEqual(line({}, {'a': (False, b'a'), 'b': (False, b'fixed')}, '1.1.0'),
                         '1.1.0: Kept 그대로 얹힘, Taken 이미 반영')
        self.assertIn('제거 후보', line({}, ours, '1.1.0'))
        held = line(dict(line='0.39'), ours, '0.40.0')
        self.assertIn('0.39에서는 아직 필요', held)
        self.assertNotIn('제거 후보', held)
        self.assertIn('제거 후보', line(dict(line='0.39'), ours, '0.39.7'))

    def fork(self, changes, files):
        """A repository whose `vendor/lib` holds `files` and a README with `changes`."""
        git = monitor['git']
        git(self.work, 'init', '-q', '-b', 'main')
        folder = self.work / 'vendor/lib'
        for path, content in files.items():
            (folder / path).parent.mkdir(parents=True, exist_ok=True)
            (folder / path).write_text(content)
        (folder / 'UPSTREAM.toml').write_text('crate="lib"\nversion="1.0.0"\nsha256="pin"\nwhy="a local fix"')
        (self.work / 'rust-toolchain.toml').write_text('[toolchain]\nchannel = "1.96.1"\n')
        self.readme(folder, changes)
        return folder

    def readme(self, folder, changes):
        (folder / 'README.ducktape.md').write_text('# lib, ours\n\n## Changes\n\n' + changes + '\n## Notes\n\nNone.\n')

    def commit(self, title):
        git = monitor['git']
        git(self.work, 'add', '.')
        git(self.work, '-c', 'user.name=test', '-c', 'user.email=test@example.org', 'commit', '-qm', title)
        return git(self.work, 'rev-parse', 'HEAD').decode().strip()

    def test_a_readme_that_leaves_something_out_is_refused(self):
        host = self.work / 'crates/host/tests.rs'
        host.parent.mkdir(parents=True)
        host.write_text('fn the_host_sees_it() {}')
        fixed = """- **The fix.** A sentence naming `src/other.rs` in passing.
  Files: `src/lib.rs`.
  Tests: `it_holds`; `crates/host/tests.rs`:
  `the_host_sees_it`.
"""
        folder = self.fork(fixed, {'src/lib.rs': 'fn it_holds() {}'})
        unstated = monitor['unstated']
        self.assertEqual(unstated(folder, {'src/lib.rs'}), [])
        self.assertIn('src/new.rs', unstated(folder, {'src/lib.rs', 'src/new.rs'})[0])
        self.assertIn('src/lib.rs', unstated(folder, set())[0])
        self.readme(folder, fixed.replace('`src/lib.rs`', '`src/`'))
        self.assertEqual(unstated(folder, {'src/lib.rs', 'src/new.rs'}), [])
        self.assertIn('src/', unstated(folder, set())[0])
        self.readme(folder, fixed.replace('the_host_sees_it', 'it_is_gone'))
        self.assertIn('it_is_gone', unstated(folder, None)[0])
        self.readme(folder, fixed.replace('tests.rs', 'moved.rs'))
        self.assertIn('crates/host/moved.rs', unstated(folder, None)[0])
        self.readme(folder, '- **Untested.** Why.\n  Files: `src/lib.rs`.\n')
        self.assertIn('시험', unstated(folder, {'src/lib.rs'})[0])
        self.readme(folder, '- **Untested.** Why.\n  Files: `src/lib.rs`.\n  Tests: none, it is a build flag.\n')
        self.assertEqual(unstated(folder, {'src/lib.rs'}), [])

    def test_a_change_to_a_copy_changes_its_readme(self):
        stated = '- **The fix.** Why.\n  Files: `src/lib.rs`.\n  Tests: `it_holds`.\n'
        folder = self.fork(stated, {'src/lib.rs': 'fn it_holds() {}'})
        main = self.commit('the fork')
        source = lambda spec, work: ('1.0.0', [], lambda tag: {'src/lib.rs': (False, b'')})
        def look():
            with patch.dict(state, upstream=source):
                return monitor['check_stated'](folder, self.work, main)
        self.assertEqual(look(), ([], []))
        (folder / 'src/lib.rs').write_text('fn it_holds() {} // and more')
        self.commit('a second change')
        self.assertIn('README를 고치지 않은 변경: src/lib.rs', look()[1])
        self.readme(folder, stated.replace('Why.', 'Why, and more.'))
        self.commit('and its words')
        self.assertEqual(look(), ([], []))

    def test_an_untouched_copy_is_not_compared_again(self):
        folder = self.fork('- **The fix.** Why.\n  Files: `src/lib.rs`.\n  Tests: `gone`.\n', {'src/lib.rs': ''})
        main = self.commit('the fork')
        with patch.dict(state, upstream=lambda *args: self.fail('downloaded')):
            _, problems = monitor['check_stated'](folder, self.work, main)
        self.assertIn('gone', problems[0])

    def test_a_copy_kept_for_an_older_rust_goes_with_it(self):
        folder = self.fork('- **The fix.** Why.\n  Files: `src/lib.rs`.\n  Tests: `holds`.\n', {'src/lib.rs': 'fn holds() {}'})
        with (folder / 'UPSTREAM.toml').open('a') as record:
            record.write('\nuntil_rust = "1.100"\n')
        main = self.commit('the fork')
        look = lambda: monitor['check_stated'](folder, self.work, main)[1]
        self.assertEqual(look(), [])
        for channel in ('1.100', '1.100.1', '1.102.0'):
            (self.work / 'rust-toolchain.toml').write_text(f'[toolchain]\nchannel = "{channel}"\n')
            self.assertIn('제거 대상', look()[0])

    def test_a_copy_like_its_original_is_to_be_removed(self):
        folder = self.fork('', {'src/lib.rs': 'same'})
        self.commit('the fork')
        source = lambda spec, work: ('1.0.0', ['2.0.0'], lambda tag: {'src/lib.rs': (False, b'same')})
        with patch.dict(state, upstream=source):
            self.assertIn('제거 후보', monitor['check'](folder, self.work)[0][0])

    def test_a_change_is_read_from_where_it_left_main_and_keeps_its_history(self):
        git = monitor['git']
        self.fork('', {'src/lib.rs': 'same'})
        with tempfile.TemporaryDirectory() as temp:
            for flags in ([], ['--depth=1']):
                left = self.commit(f'main{len(flags)}')
                clone = Path(temp) / f'clone{len(flags)}'
                git(self.work, 'clone', '-q', *flags, 'file://' + str(self.work), str(clone))
                who = ['-c', 'user.name=test', '-c', 'user.email=test@example.org']
                git(clone, *who, 'commit', '-q', '--allow-empty', '-m', 'a change')
                (self.work / 'vendor/lib/src/lib.rs').write_text(f'moved on{len(flags)}')
                self.commit('main moves on')
                (self.work / 'vendor/lib/src/lib.rs').write_text(f'and on{len(flags)}')
                git(clone, 'fetch', '-q', 'origin', 'main:refs/remotes/origin/main')
                for _ in range(2):
                    self.assertEqual(monitor['left_main'](clone), left)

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
        lies = monitor['lies']({'src/file'}, source(base), tree(b'local'), source(targets[0]), repo)
        self.assertEqual(lies, '충돌 src/file')

    def test_one_failure_does_not_hide_the_other_copies(self):
        vendor = self.work / 'vendor'
        for name in ('git', 'crate'):
            (vendor / name).mkdir(parents=True)
        def look(path, work):
            if path.name == 'git':
                raise OSError('offline')
            return ['1.0.0: 그대로'], []
        printed = io.StringIO()
        with contextlib.redirect_stdout(printed):
            self.assertFalse(monitor['report'](vendor, self.work, look))
        self.assertEqual(printed.getvalue(), 'crate: 1.0.0: 그대로\ngit: 비교 실패: offline\n')


if __name__ == '__main__':
    unittest.main()
