import tempfile
import unittest
from pathlib import Path
from unittest import mock

import builder


class BuilderTests(unittest.TestCase):
    def test_python_cache_cleanup_stays_inside_project_sources(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source_cache = root / "tests" / "__pycache__"
            target_cache = root / "target" / "__pycache__"
            venv_cache = root / ".venv" / "Lib" / "__pycache__"
            for cache in (source_cache, target_cache, venv_cache):
                cache.mkdir(parents=True)
                (cache / "module.pyc").write_bytes(b"cache")

            with mock.patch.object(builder, "ROOT", root):
                builder.clean_project_python_caches()

            self.assertFalse(source_cache.exists())
            self.assertTrue((target_cache / "module.pyc").is_file())
            self.assertTrue((venv_cache / "module.pyc").is_file())

    def test_setup_build_intermediates_are_removed(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            target_exe = root / "paperpc.exe"
            icon = root / "PaperPC.ico"
            output = root / "output"
            output.mkdir()
            target_exe.write_bytes(b"executable")
            icon.write_bytes(b"icon")

            def fake_run(command: list[str]) -> str:
                build_dir = Path(command[command.index("--specpath") + 1])
                self.assertTrue((build_dir / "build-info.json").is_file())
                (output / "PaperPC-Setup.exe").write_bytes(b"setup")
                return ""

            with (
                mock.patch.object(builder, "ROOT", root),
                mock.patch.object(builder, "TARGET_EXE", target_exe),
                mock.patch.object(builder, "SETUP_ICON", icon),
                mock.patch.object(builder, "run", side_effect=fake_run),
            ):
                setup = builder.build_setup("1.2.3", output)

            self.assertTrue(setup.is_file())
            self.assertEqual(list((root / "target").iterdir()), [])


if __name__ == "__main__":
    unittest.main()
