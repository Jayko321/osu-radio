import shutil
import tempfile
import unittest
from pathlib import Path

from prepare_version import LOCKFILE, MANIFESTS, next_version, prepare_repo


class PrepareVersionTests(unittest.TestCase):
    def test_keeps_untagged_version_without_modifying_files(self):
        self.assertEqual(next_version('0.1.0-alpha.4', {'v0.1.0-alpha.3'}), ('0.1.0-alpha.4', False))

    def test_increments_existing_prerelease_past_highest_matching_tag(self):
        tags = {'v0.1.0-alpha.3', 'v0.1.0-alpha.4', 'v0.1.0-alpha.6'}
        self.assertEqual(next_version('0.1.0-alpha.4', tags), ('0.1.0-alpha.7', True))
        self.assertEqual(next_version('0.1.0-alpha', {'v0.1.0-alpha'}), ('0.1.0-alpha.2', True))
        self.assertEqual(next_version('0.1.0', {'v0.1.0', 'v0.1.1'}), ('0.1.2', True))

    def test_apply_updates_qt_server_and_lockfile_only(self):
        repo = Path(__file__).resolve().parents[2]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for rel in (*MANIFESTS, LOCKFILE):
                dest = root / rel
                dest.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy(repo / rel, dest)

            version, changed = prepare_repo(root, {'v0.1.0-alpha.4'}, apply=True)
            self.assertEqual((version, changed), ('0.1.0-alpha.5', True))
            for rel in MANIFESTS:
                self.assertIn('version = "0.1.0-alpha.5"', (root / rel).read_text())
            lock = (root / LOCKFILE).read_text()
            self.assertIn('name = "osu-radio-qt"\nversion = "0.1.0-alpha.5"', lock)
            self.assertIn('name = "osu-radio-server"\nversion = "0.1.0-alpha.5"', lock)
            self.assertNotIn('version = "0.1.0-alpha.4"', lock)


if __name__ == '__main__':
    unittest.main()
