from __future__ import annotations

import hashlib
import io
import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from setup_app import updater


class VersionTests(unittest.TestCase):
    def test_compares_stable_versions(self) -> None:
        self.assertTrue(updater.is_newer_version("1.2.0", "1.1.9"))
        self.assertFalse(updater.is_newer_version("1.2.0", "1.2.0"))
        with self.assertRaises(updater.UpdateError):
            updater.is_newer_version("1.2", "1.1.9")

    def test_orders_beta_versions_before_stable_release(self) -> None:
        self.assertTrue(
            updater.is_newer_version("1.0.0-beta.10", "1.0.0-beta.9")
        )
        self.assertTrue(updater.is_newer_version("1.0.0", "1.0.0-beta.10"))
        self.assertFalse(updater.is_newer_version("1.0.0-beta.10", "1.0.0"))
        with self.assertRaises(updater.UpdateError):
            updater.version_tuple("1.0.0-beta.01")


class ReleaseTests(unittest.TestCase):
    def test_latest_release_requires_manifest_and_api_digests_to_match(self) -> None:
        setup_content = b"setup payload"
        setup_digest = hashlib.sha256(setup_content).hexdigest()
        manifest_bytes = json.dumps(
            {
                "version": "1.2.0",
                "assets": [
                    {
                        "name": updater.SETUP_ASSET_NAME,
                        "size": len(setup_content),
                        "sha256": setup_digest,
                    }
                ],
            }
        ).encode()
        manifest_digest = hashlib.sha256(manifest_bytes).hexdigest()
        api_release = {
            "tag_name": "v1.2.0",
            "draft": False,
            "prerelease": False,
            "assets": [
                {
                    "name": updater.MANIFEST_ASSET_NAME,
                    "browser_download_url": (
                        "https://github.com/Sandbox-Duo/PaperPC/releases/download/"
                        "v1.2.0/latest.json"
                    ),
                    "digest": f"sha256:{manifest_digest}",
                },
                {
                    "name": updater.SETUP_ASSET_NAME,
                    "browser_download_url": (
                        "https://github.com/Sandbox-Duo/PaperPC/releases/download/"
                        "v1.2.0/PaperPC-Setup.exe"
                    ),
                    "digest": f"sha256:{setup_digest}",
                    "size": len(setup_content),
                },
            ],
        }
        with mock.patch.object(
            updater,
            "_read_https",
            side_effect=[json.dumps(api_release).encode(), manifest_bytes],
        ):
            release = updater.latest_release()
        self.assertEqual(release.version, "1.2.0")
        self.assertEqual(release.setup_sha256, setup_digest)

        api_release["assets"][0]["digest"] = "sha256:" + ("0" * 64)
        with mock.patch.object(
            updater,
            "_read_https",
            side_effect=[json.dumps(api_release).encode(), manifest_bytes],
        ):
            with self.assertRaises(updater.UpdateError):
                updater.latest_release()

    def test_release_asset_url_cannot_point_to_an_external_host(self) -> None:
        for url in (
            "https://github.com:8443/Sandbox-Duo/PaperPC/releases/download/"
            "v1.2.0/PaperPC-Setup.exe",
        ):
            with self.subTest(url=url), self.assertRaises(updater.UpdateError):
                updater._asset_url(
                    {"browser_download_url": url},
                    "v1.2.0",
                    updater.SETUP_ASSET_NAME,
                )

    def test_setup_download_is_cached_only_after_hash_verification(self) -> None:
        content = b"verified setup"
        release = updater.LatestRelease(
            version="1.2.0",
            tag="v1.2.0",
            setup_url="https://github.com/Sandbox-Duo/PaperPC/releases/download/v1.2.0/PaperPC-Setup.exe",
            setup_sha256=hashlib.sha256(content).hexdigest(),
            setup_size=len(content),
        )

        class FakeResponse(io.BytesIO):
            headers = {"Content-Length": str(len(content))}

            def geturl(self) -> str:
                return release.setup_url

        with tempfile.TemporaryDirectory() as temporary:
            cache = Path(temporary)
            with mock.patch.object(updater, "urlopen", return_value=FakeResponse(content)):
                downloaded = updater.download_setup(release, cache)
            self.assertEqual(downloaded.read_bytes(), content)

            bad_release = updater.LatestRelease(
                release.version,
                release.tag,
                release.setup_url,
                "0" * 64,
                release.setup_size,
            )
            with mock.patch.object(updater, "urlopen", return_value=FakeResponse(content)):
                with self.assertRaises(updater.UpdateError):
                    updater.download_setup(bad_release, cache)
            self.assertFalse(any(cache.glob("*.part")))
            self.assertEqual(downloaded.read_bytes(), content)


class InstallationTests(unittest.TestCase):
    def test_install_preserves_user_data_and_updates_only_install_files(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            appdata = root / "Roaming"
            local = root / "Local"
            install_dir = root / "Programs" / "PaperPC"
            appdata_paperpc = appdata / "PaperPC"
            appdata_paperpc.mkdir(parents=True)
            settings = appdata_paperpc / "settings.json"
            customizations = appdata_paperpc / "customizations" / "theme.lua"
            customizations.parent.mkdir()
            settings.write_text('{"theme":"dark"}', encoding="utf-8")
            customizations.write_text("return {}", encoding="utf-8")
            app_payload = root / "PaperPC-payload.exe"
            setup_payload = root / "PaperPC-Setup-payload.exe"
            app_payload.write_bytes(b"app v1")
            setup_payload.write_bytes(b"setup v1")
            state_path = local / "PaperPC" / "setup-state.json"

            with mock.patch.dict(
                os.environ,
                {"APPDATA": str(appdata), "LOCALAPPDATA": str(local)},
            ):
                updater.install_payload(
                    app_payload,
                    install_dir,
                    "1.0.0",
                    setup_payload=setup_payload,
                    state_path=state_path,
                )
                app_payload.write_bytes(b"app v2")
                setup_payload.write_bytes(b"setup v2")
                updater.install_payload(
                    app_payload,
                    install_dir,
                    "1.1.0",
                    setup_payload=setup_payload,
                    state_path=state_path,
                )

            self.assertEqual((install_dir / "PaperPC.exe").read_bytes(), b"app v2")
            self.assertEqual(
                (install_dir / updater.SETUP_ASSET_NAME).read_bytes(),
                b"setup v2",
            )
            self.assertEqual(settings.read_text(encoding="utf-8"), '{"theme":"dark"}')
            self.assertEqual(customizations.read_text(encoding="utf-8"), "return {}")
            state = json.loads(state_path.read_text(encoding="utf-8"))
            self.assertEqual(state["installed_version"], "1.1.0")
            self.assertEqual(updater.last_install_dir(state_path), install_dir)

    def test_install_directory_cannot_be_user_configuration_directory(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            appdata = Path(temporary) / "Roaming"
            with mock.patch.dict(os.environ, {"APPDATA": str(appdata)}):
                with self.assertRaises(updater.UpdateError):
                    updater.validate_install_dir(appdata / "PaperPC" / "install")


if __name__ == "__main__":
    unittest.main()
