import tempfile
import unittest
import zipfile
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


    def test_repo_files_excludes_docs_and_local_only_notes(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for relative in [
                "docs/index.html",
                "docs/decisions/0001.md",
                "AGENTS.md",
                "TODOS_PRINCIPIOS.md",
                "PaperPC.md",
                "examples/minimal.lua",
                "src/main.rs",
            ]:
                target = root / relative
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_text("x", encoding="utf-8")
            listed = "\n".join(
                [
                    "docs/index.html",
                    "docs/decisions/0001.md",
                    "AGENTS.md",
                    "TODOS_PRINCIPIOS.md",
                    "PaperPC.md",
                    "examples/minimal.lua",
                    "src/main.rs",
                ]
            )
            with (
                mock.patch.object(builder, "ROOT", root),
                mock.patch.object(builder, "run", return_value=listed),
            ):
                files = builder.repo_files()
            self.assertEqual(
                [path.relative_to(root).as_posix() for path in files],
                ["examples/minimal.lua", "src/main.rs"],
            )

    def test_portable_zip_has_examples_and_link_files_but_no_docs(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "examples" / "lua-templates").mkdir(parents=True)
            (root / "examples" / "lua-templates" / "demo.lua").write_text(
                "-- demo", encoding="utf-8"
            )
            (root / "docs").mkdir()
            (root / "docs" / "index.html").write_text("<html></html>", encoding="utf-8")
            exe = root / "paperpc.exe"
            exe.write_bytes(b"exe")
            dll = root / "paperpc_hook_host.dll"
            dll.write_bytes(b"dll")
            setup = root / "PaperPC-Setup.exe"
            setup.write_bytes(b"setup")
            output = root / "portable.zip"
            with (
                mock.patch.object(builder, "ROOT", root),
                mock.patch.object(builder, "TARGET_EXE", exe),
                mock.patch.object(builder, "TARGET_HOST_DLL", dll),
            ):
                builder.create_portable_zip("1.2.3", output, setup)
            prefix = "PaperPC-1.2.3-windows-x64"
            with zipfile.ZipFile(output) as archive:
                names = archive.namelist()
                self.assertIn(f"{prefix}/examples/lua-templates/demo.lua", names)
                self.assertIn(f"{prefix}/Tool Website.txt", names)
                self.assertIn(f"{prefix}/Tool Docs Website.txt", names)
                self.assertFalse(any("/docs/" in name for name in names))
                website = archive.read(f"{prefix}/Tool Website.txt").decode("utf-8")
                docs = archive.read(f"{prefix}/Tool Docs Website.txt").decode("utf-8")
                self.assertIn(builder.TOOL_WEBSITE_URL, website)
                self.assertIn(builder.TOOL_DOCS_WEBSITE_URL, docs)

    def test_source_zip_has_link_files_and_examples_but_no_docs(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "examples").mkdir()
            example = root / "examples" / "minimal.lua"
            example.write_text("return {}", encoding="utf-8")
            output = root / "source.zip"
            with (
                mock.patch.object(builder, "ROOT", root),
                mock.patch.object(builder, "repo_files", return_value=[example]),
            ):
                count = builder.create_source_zip("1.2.3", output)
            self.assertEqual(count, 3)
            prefix = "PaperPC-1.2.3"
            with zipfile.ZipFile(output) as archive:
                names = archive.namelist()
                self.assertIn(f"{prefix}/examples/minimal.lua", names)
                self.assertIn(f"{prefix}/Tool Website.txt", names)
                self.assertIn(f"{prefix}/Tool Docs Website.txt", names)
                self.assertFalse(any("/docs/" in name for name in names))

if __name__ == "__main__":
    unittest.main()
