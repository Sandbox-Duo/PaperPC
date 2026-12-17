from __future__ import annotations

import argparse
import ctypes
import json
import os
import subprocess
import sys
import threading
import time
from pathlib import Path
from typing import Any

import webview

from setup_app.updater import (
    LatestRelease,
    UpdateError,
    create_quit_request,
    download_setup,
    install_payload,
    is_newer_version,
    last_install_dir,
    latest_release,
    load_install_state,
    request_process_close,
    save_install_state,
    user_data_dir,
    update_check_marker_path,
    validate_install_dir,
    wait_for_process_exit,
)


def resource_path(relative_path: str) -> Path:
    bundle_root = Path(getattr(sys, "_MEIPASS", Path(__file__).resolve().parents[1]))
    return bundle_root / relative_path


def read_build_version() -> str:
    build_info = resource_path("build-info.json")
    try:
        info = json.loads(build_info.read_text(encoding="utf-8"))
    except FileNotFoundError:
        import tomllib

        with (Path(__file__).resolve().parents[1] / "Cargo.toml").open("rb") as source:
            info = {"version": tomllib.load(source)["workspace"]["package"]["version"]}
    except (OSError, json.JSONDecodeError, KeyError, TypeError) as error:
        raise UpdateError(f"Não foi possível ler a versão incluída no Setup: {error}") from error
    version = info.get("version")
    if not isinstance(version, str):
        raise UpdateError("O Setup não contém uma versão válida.")
    return version


APP_VERSION = read_build_version()
WEBVIEW_URL = resource_path("setup_app/index.html").as_uri()
APP_PAYLOAD = resource_path("PaperPC.exe")
HOOK_HOST_PAYLOAD = resource_path("paperpc_hook_host.dll")


def append_update_log(message: str) -> None:
    log_path = user_data_dir() / "setup.log"
    try:
        log_path.parent.mkdir(parents=True, exist_ok=True)
        with log_path.open("a", encoding="utf-8") as log:
            log.write(f"{time.strftime('%Y-%m-%d %H:%M:%S')} {message}\n")
    except OSError as error:
        raise UpdateError(f"{message}; não foi possível escrever o registo '{log_path}': {error}") from error


def report_background_error(message: str) -> None:
    try:
        append_update_log(message)
    except UpdateError as error:
        show_error(str(error))


def show_error(message: str) -> None:
    if os.name == "nt":
        ctypes.windll.user32.MessageBoxW(None, message, "PaperPC Setup", 0x10)


def launch_paperpc(app_path: Path) -> None:
    try:
        subprocess.Popen([str(app_path)], cwd=str(app_path.parent))
    except OSError as error:
        raise UpdateError(f"O PaperPC foi instalado, mas não arrancou: {error}") from error


def launch_update_setup(setup_path: Path, install_dir: Path) -> None:
    command = [
        str(setup_path),
        "--apply-update",
        "--install-dir",
        str(install_dir),
    ]
    try:
        subprocess.Popen(
            command,
            cwd=str(install_dir),
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0x08000000),
        )
    except OSError as error:
        raise UpdateError(f"Não foi possível iniciar o instalador verificado: {error}") from error


class SetupApi:
    def __init__(
        self,
        *,
        install_dir: Path | None = None,
        current_version: str = APP_VERSION,
        parent_pid: int | None = None,
        pending_release: LatestRelease | None = None,
        pending_setup: Path | None = None,
    ) -> None:
        self.install_dir = install_dir or last_install_dir()
        self.current_version = current_version
        self.parent_pid = parent_pid
        self.pending_release = pending_release
        self.pending_setup = pending_setup
        self.window: Any = None
        self._lock = threading.Lock()

    def get_state(self) -> dict[str, str | bool]:
        state = load_install_state()
        saved_path = state.get("install_dir")
        installed_version = state.get("installed_version")
        if (
            isinstance(saved_path, str)
            and Path(saved_path).resolve() == self.install_dir.resolve()
            and isinstance(installed_version, str)
        ):
            current_version = installed_version
        else:
            current_version = self.current_version
        return {
            "installDir": str(self.install_dir),
            "currentVersion": current_version,
            "setupVersion": self.current_version,
            "updateReady": self.pending_release is not None,
        }

    def browse_directory(self, current: str | None = None) -> str | None:
        if self.window is None:
            raise UpdateError("A janela do Setup ainda não está pronta.")
        initial = current or str(self.install_dir)
        selection = self.window.create_file_dialog(
            webview.FOLDER_DIALOG,
            allow_multiple=False,
            directory=initial,
        )
        if not selection:
            return None
        return str(selection[0])

    def check_updates(self, install_dir: str | None = None) -> dict[str, object]:
        with self._lock:
            if install_dir:
                try:
                    self.install_dir = validate_install_dir(install_dir)
                except UpdateError as error:
                    return {"ok": False, "message": str(error)}
            release = latest_release()
            current_version = self._installed_version()
            if not is_newer_version(release.version, current_version):
                self.pending_release = None
                self.pending_setup = None
                return {
                    "ok": True,
                    "available": False,
                    "message": f"O PaperPC já está actualizado ({current_version}).",
                }
            setup = download_setup(release, user_data_dir() / "updates")
            self.pending_release = release
            self.pending_setup = setup
            return {
                "ok": True,
                "available": True,
                "version": release.version,
                "message": (
                    f"A versão {release.version} foi descarregada e verificada. "
                    "Confirma para fechar o PaperPC e instalar."
                ),
            }

    def _installed_version(self) -> str:
        state = load_install_state()
        saved_path = state.get("install_dir")
        installed_version = state.get("installed_version")
        if (
            isinstance(saved_path, str)
            and Path(saved_path).resolve() == self.install_dir.resolve()
            and isinstance(installed_version, str)
        ):
            return installed_version
        return self.current_version

    def install(self, install_dir: str, launch_after_install: bool = True) -> dict[str, object]:
        try:
            self.install_dir = validate_install_dir(install_dir)
        except UpdateError as error:
            return {"ok": False, "message": str(error)}
        if self.pending_release is not None and self.pending_setup is not None:
            if self.parent_pid is not None:
                threading.Thread(target=self._close_and_update, daemon=True).start()
                return {
                    "ok": True,
                    "pending": True,
                    "message": "A fechar o PaperPC. A actualização será instalada e a aplicação reiniciada.",
                }
            try:
                launch_update_setup(self.pending_setup, self.install_dir)
            except UpdateError as error:
                return {"ok": False, "message": str(error)}
            return {
                "ok": True,
                "pending": True,
                "message": "O Setup verificado foi iniciado para instalar a actualização.",
            }

        if not APP_PAYLOAD.is_file():
            return {
                "ok": False,
                "message": "O executável PaperPC não está incluído neste pacote do Setup.",
            }
        try:
            setup_payload = Path(sys.executable) if getattr(sys, "frozen", False) else None
            app_path = install_payload(
                APP_PAYLOAD,
                self.install_dir,
                self.current_version,
                setup_payload=setup_payload,
                hook_host_payload=HOOK_HOST_PAYLOAD if HOOK_HOST_PAYLOAD.is_file() else None,
            )
            if launch_after_install:
                launch_paperpc(app_path)
        except (OSError, UpdateError) as error:
            return {"ok": False, "message": str(error)}
        return {
            "ok": True,
            "installed": True,
            "message": f"PaperPC {self.current_version} instalado em {app_path.parent}.",
        }

    def _close_and_update(self) -> None:
        assert self.pending_setup is not None
        assert self.pending_release is not None
        assert self.parent_pid is not None
        marker = None
        try:
            marker = create_quit_request(self.parent_pid)
            request_process_close(self.parent_pid, self.install_dir)
            if not wait_for_process_exit(self.parent_pid):
                raise UpdateError(
                    "O PaperPC não fechou dentro do tempo previsto. "
                    "A versão actual foi mantida; fecha a aplicação e volta a tentar."
                )
            launch_update_setup(self.pending_setup, self.install_dir)
        except (OSError, UpdateError) as error:
            message = str(error)
            try:
                append_update_log(f"Falha ao aplicar {self.pending_release.version}: {error}")
            except UpdateError as log_error:
                message = f"{message}\n\n{log_error}"
            show_error(message)
        finally:
            if marker is not None:
                try:
                    marker.unlink(missing_ok=True)
                except OSError as error:
                    report_background_error(f"Não foi possível remover o pedido de fecho: {error}")
            if self.window is not None:
                self.window.destroy()


def create_window(api: SetupApi, *, update_mode: bool = False) -> None:
    title = "PaperPC — Actualização" if update_mode else "PaperPC Setup"
    window = webview.create_window(
        title,
        url=WEBVIEW_URL,
        js_api=api,
        width=940,
        height=680,
        min_size=(760, 560),
        background_color="#0b1020",
        text_select=True,
    )
    api.window = window
    webview.start(debug=False)


def run_background_check(current_version: str, install_dir: str, parent_pid: int) -> int:
    marker = update_check_marker_path(parent_pid)
    try:
        state = load_install_state()
        last_check = state.get("last_update_check", 0)
        if isinstance(last_check, (int, float)) and time.time() - last_check < 24 * 60 * 60:
            return 0
        state["last_update_check"] = int(time.time())
        save_install_state(state)
        release = latest_release()
        if not is_newer_version(release.version, current_version):
            return 0
        setup = download_setup(release, user_data_dir() / "updates")
        api = SetupApi(
            install_dir=Path(install_dir),
            current_version=current_version,
            parent_pid=parent_pid,
            pending_release=release,
            pending_setup=setup,
        )
        create_window(api, update_mode=True)
        return 0
    except (OSError, UpdateError) as error:
        report_background_error(f"Falha na verificação automática: {error}")
        return 1
    finally:
        try:
            marker.unlink(missing_ok=True)
        except OSError as error:
            report_background_error(f"Não foi possível remover o marcador de verificação: {error}")


def apply_update(install_dir: str) -> int:
    if not APP_PAYLOAD.is_file():
        show_error("O novo Setup não contém PaperPC.exe.")
        return 1
    try:
        app_path = install_payload(
            APP_PAYLOAD,
            install_dir,
            APP_VERSION,
            setup_payload=Path(sys.executable) if getattr(sys, "frozen", False) else None,
            hook_host_payload=HOOK_HOST_PAYLOAD if HOOK_HOST_PAYLOAD.is_file() else None,
        )
        launch_paperpc(app_path)
        return 0
    except (OSError, UpdateError) as error:
        show_error(str(error))
        return 1


def main() -> int:
    parser = argparse.ArgumentParser(description="Setup e actualizador do PaperPC")
    parser.add_argument("--check-update", action="store_true")
    parser.add_argument("--apply-update", action="store_true")
    parser.add_argument("--install-dir")
    parser.add_argument("--current-version", default=APP_VERSION)
    parser.add_argument("--parent-pid", type=int)
    args = parser.parse_args()

    if args.check_update:
        if not args.install_dir or args.parent_pid is None:
            parser.error("--check-update requer --install-dir e --parent-pid")
        return run_background_check(args.current_version, args.install_dir, args.parent_pid)
    if args.apply_update:
        if not args.install_dir:
            parser.error("--apply-update requer --install-dir")
        return apply_update(args.install_dir)
    try:
        create_window(SetupApi())
        return 0
    except (OSError, UpdateError) as error:
        show_error(str(error))
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
