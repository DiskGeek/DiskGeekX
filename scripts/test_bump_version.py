import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from bump_version import next_version


class VersionTests(unittest.TestCase):
    def test_carry(self):
        for old, level, expected in [
            ('0.9.1', 'minor', '1.0.0'),
            ('1.0.0', 'patch', '1.0.1'),
            ('1.0.9', 'patch', '1.1.0'),
            ('1.9.9', 'patch', '2.0.0'),
            ('9.9.9', 'major', '10.0.0'),
        ]:
            self.assertEqual(next_version(old, level), expected)

    def test_preview_and_apply(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            script = root / 'scripts/bump_version.py'
            script.parent.mkdir()
            script.write_bytes(Path(__file__).with_name(script.name).read_bytes())
            package = b'name = "spacelens"\r\nversion = "1.9.9"\r\n'
            dep = b'[[package]]\r\nname = "other"\r\nversion = "1.9.9"\r\n'
            manifest, lock = root / 'Cargo.toml', root / 'Cargo.lock'
            manifest.write_bytes(b'[package]\r\n' + package)
            lock.write_bytes(dep + b'[[package]]\r\n' + package)
            cmd = [sys.executable, str(script), 'patch']
            subprocess.run(cmd, check=True, capture_output=True)
            self.assertTrue(manifest.read_bytes().endswith(package))
            self.assertTrue(lock.read_bytes().endswith(package))
            subprocess.run(cmd + ['--apply'], check=True, capture_output=True)
            for path in (manifest, lock):
                self.assertTrue(path.read_bytes().endswith(package.replace(b'1.9.9', b'2.0.0')))
            self.assertTrue(lock.read_bytes().startswith(dep))
