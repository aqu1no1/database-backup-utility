import unittest

from ci_changes import classify

ALL = {'rust': True, 'angular': True, 'tauri': True}


class CiChangesTests(unittest.TestCase):
    def test_docs_only_skips_every_group(self):
        paths = ['README.md', 'docs/CI.md', 'CHANGELOG.md', '.github/pull_request_template.md']
        self.assertEqual(classify(paths), {'rust': False, 'angular': False, 'tauri': False})

    def test_angular_only_skips_rust(self):
        paths = ['apps/desktop/src/app/app.ts', 'pnpm-lock.yaml', 'docs/desktop.md']
        self.assertEqual(classify(paths), {'rust': False, 'angular': True, 'tauri': True})

    def test_rust_only_skips_angular(self):
        for path in ('crates/core/src/lib.rs', 'Cargo.lock', 'apps/desktop/src-tauri/src/main.rs'):
            self.assertEqual(classify([path]), {'rust': True, 'angular': False, 'tauri': True})

    def test_contract_fixtures_are_read_by_both_sides(self):
        self.assertEqual(classify(['apps/desktop/src/app/core/tauri/contract/errors.json']), ALL)

    def test_markdown_inside_rust_sources_still_runs_rust(self):
        self.assertTrue(classify(['crates/core/README.md'])['rust'])

    def test_unknown_or_missing_paths_run_everything(self):
        for paths in ([], ['.github/workflows/ci.yml'], ['novo-diretorio/arquivo']):
            self.assertEqual(classify(paths), ALL)


if __name__ == '__main__':
    unittest.main()
