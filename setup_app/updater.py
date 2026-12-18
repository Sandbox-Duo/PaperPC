from __future__ import annotations

import ctypes
import hashlib
import json
import os
import re
import shutil
import tempfile
import time
from ctypes import wintypes
from dataclasses import dataclass
from pathlib import Path
from urllib.error import HTTPError, URLError
from urllib.parse import quote, urlsplit
from urllib.request import Request, urlopen

REPOSITORY = "Sandbox-Duo/PaperPC"
RELEASE_API_URL = f"https://api.github.com/repos/{REPOSITORY}/releases/latest"
SETUP_ASSET_NAME = "PaperPC-Setup.exe"
MANIFEST_ASSET_NAME = "latest.json"
MAX_MANIFEST_BYTES = 2 * 1024 * 1024
MAX_SETUP_BYTES = 512 * 1024 * 1024
GITHUB_DOWNLOAD_HOSTS = {
    "github.com",
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
}


class UpdateError(RuntimeError):
    """A release, download, or installation could not be verified or completed."""


@dataclass(frozen=True)
class LatestRelease:
    version: str
    tag: str
    setup_url: str
    setup_sha256: str
    setup_size: int


def version_tuple(
    value: str,
) -> tuple[int, int, int, int, tuple[tuple[int, int | str], ...]]:
    match = re.fullmatch(
        r"v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?",
        value.strip(),
    )
    if match is None:
        raise UpdateError(f"Versão inválida no feed: {value!r}")
    major, minor, patch = (int(part) for part in match.groups()[:3])
    prerelease = match.group(4)
    if prerelease is None:
        return major, minor, patch, 1, ()

    identifiers: list[tuple[int, int | str]] = []
    for identifier in prerelease.split("."):
        if identifier.isdigit():
            if len(identifier) > 1 and identifier.startswith("0"):
                raise UpdateError(f"Versão inválida no feed: {value!r}")
            identifiers.append((0, int(identifier)))
        else:
            identifiers.append((1, identifier))
    return major, minor, patch, 0, tuple(identifiers)


def is_newer_version(candidate: str, current: str) -> bool:
    return version_tuple(candidate) > version_tuple(current)


def user_data_dir() -> Path:
    base = os.environ.get("LOCALAPPDATA")
    if not base:
        base = str(Path.home() / "AppData" / "Local")
    return Path(base) / "PaperPC"


def install_state_path() -> Path:
    return user_data_dir() / "setup-state.json"


def load_install_state(path: Path | None = None) -> dict[str, object]:
    state_path = path or install_state_path()
    try:
        content = state_path.read_text(encoding="utf-8")
    except FileNotFoundError:
        return {}
    except OSError as error:
        raise UpdateError(f"Não foi possível ler o estado do Setup: {error}") from error
    try:
        state = json.loads(content)
    except json.JSONDecodeError as error:
        raise UpdateError(f"Estado do Setup inválido em {state_path}: {error}") from error
    if not isinstance(state, dict):
        raise UpdateError(f"Estado do Setup inválido em {state_path}.")
    return state


def save_install_state(state: dict[str, object], path: Path | None = None) -> None:
    state_path = path or install_state_path()
    temporary: Path | None = None
    try:
        state_path.parent.mkdir(parents=True, exist_ok=True)
        temporary = state_path.with_name(f".{state_path.name}.{os.getpid()}.tmp")
        temporary.write_text(
            json.dumps(state, ensure_ascii=False, indent=2) + "\n",
            encoding="utf-8",
        )
        os.replace(temporary, state_path)
    except OSError as error:
        raise UpdateError(f"Não foi possível guardar o estado do Setup: {error}") from error
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def default_install_dir() -> Path:
    base = os.environ.get("LOCALAPPDATA")
    if not base:
        base = str(Path.home() / "AppData" / "Local")
    return Path(base) / "Programs" / "PaperPC"


def last_install_dir(path: Path | None = None) -> Path:
    state = load_install_state(path)
    saved = state.get("install_dir")
    if isinstance(saved, str) and saved.strip():
        return validate_install_dir(saved)
    return default_install_dir()


def validate_install_dir(value: str | Path) -> Path:
    candidate = Path(value).expanduser()
    if not candidate.is_absolute():
        raise UpdateError("Escolha um caminho absoluto para instalar o PaperPC.")
    candidate = Path(os.path.abspath(candidate))
    if candidate == Path(candidate.anchor):
        raise UpdateError("Não é permitido instalar o PaperPC na raiz de uma unidade.")
    if candidate.exists() and not candidate.is_dir():
        raise UpdateError("O caminho de instalação existe e não é uma pasta.")

    appdata = os.environ.get("APPDATA")
    if appdata:
        protected = (Path(appdata) / "PaperPC").resolve()
        resolved = candidate.resolve()
        if resolved == protected or protected in resolved.parents:
            raise UpdateError(
                "Escolha uma pasta de instalação fora de %APPDATA%\\PaperPC; "
                "essa pasta guarda as definições e personalizações."
            )
    return candidate


def _authorized_https_url(url: str, allowed_hosts: set[str]) -> bool:
    try:
        parsed = urlsplit(url)
        port = parsed.port
    except ValueError:
        return False
    return (
        parsed.scheme == "https"
        and parsed.hostname in allowed_hosts
        and port in (None, 443)
        and parsed.username is None
        and parsed.password is None
    )


def _read_https(
    url: str,
    *,
    allowed_hosts: set[str],
    max_bytes: int,
    accept: str = "application/octet-stream",
) -> bytes:
    if not _authorized_https_url(url, allowed_hosts):
        raise UpdateError("O feed contém um URL HTTPS não autorizado.")
    request = Request(
        url,
        headers={
            "Accept": accept,
            "User-Agent": "PaperPC-Setup",
        },
    )
    try:
        response = urlopen(request, timeout=30)
    except (HTTPError, URLError, TimeoutError, OSError) as error:
        raise UpdateError(f"Não foi possível transferir o feed de actualizações: {error}") from error
    with response:
        if not _authorized_https_url(response.geturl(), allowed_hosts):
            raise UpdateError("O servidor redireccionou o download para um domínio não autorizado.")
        content_length = response.headers.get("Content-Length")
        if content_length:
            try:
                if int(content_length) > max_bytes:
                    raise UpdateError("O ficheiro remoto excede o tamanho máximo permitido.")
            except ValueError as error:
                raise UpdateError("O servidor devolveu um Content-Length inválido.") from error
        content = response.read(max_bytes + 1)
    if len(content) > max_bytes:
        raise UpdateError("O ficheiro remoto excede o tamanho máximo permitido.")
    return content


def _asset_url(asset: object, tag: str, name: str) -> str:
    if not isinstance(asset, dict):
        raise UpdateError(f"Metadados inválidos para o recurso {name}.")
    url = asset.get("browser_download_url")
    if not isinstance(url, str):
        raise UpdateError(f"URL em falta para o recurso {name}.")
    if not _authorized_https_url(url, {"github.com"}):
        raise UpdateError(f"URL inesperado para o recurso {name}.")
    parsed = urlsplit(url)
    expected_path = f"/{REPOSITORY}/releases/download/{quote(tag, safe='')}/{name}"
    if (
        parsed.path != expected_path
        or parsed.query
        or parsed.fragment
    ):
        raise UpdateError(f"URL inesperado para o recurso {name}.")
    return url


def _digest_from_api(asset: object, name: str) -> str:
    if not isinstance(asset, dict):
        raise UpdateError(f"Metadados inválidos para o recurso {name}.")
    value = asset.get("digest")
    if not isinstance(value, str) or not value.startswith("sha256:"):
        raise UpdateError(f"GitHub não forneceu SHA-256 verificável para {name}.")
    digest = value.removeprefix("sha256:").lower()
    if re.fullmatch(r"[a-f0-9]{64}", digest) is None:
        raise UpdateError(f"SHA-256 inválido para {name}.")
    return digest


def latest_release() -> LatestRelease:
    api_bytes = _read_https(
        RELEASE_API_URL,
        allowed_hosts={"api.github.com"},
        max_bytes=MAX_MANIFEST_BYTES,
        accept="application/vnd.github+json",
    )
    try:
        release = json.loads(api_bytes)
    except json.JSONDecodeError as error:
        raise UpdateError(f"Resposta inválida da GitHub Releases API: {error}") from error
    if not isinstance(release, dict):
        raise UpdateError("A GitHub Releases API devolveu dados inválidos.")
    if release.get("draft") or release.get("prerelease"):
        raise UpdateError("A versão mais recente não é uma release estável publicada.")

    tag = release.get("tag_name")
    assets = release.get("assets")
    if not isinstance(tag, str) or not isinstance(assets, list):
        raise UpdateError("A release não contém tag ou lista de recursos.")
    def find_asset(name: str) -> object:
        matches = [
            asset
            for asset in assets
            if isinstance(asset, dict) and asset.get("name") == name
        ]
        if len(matches) != 1:
            raise UpdateError(f"A release tem de conter exactamente um {name}.")
        return matches[0]

    manifest_asset = find_asset(MANIFEST_ASSET_NAME)
    setup_asset = find_asset(SETUP_ASSET_NAME)
    manifest_url = _asset_url(manifest_asset, tag, MANIFEST_ASSET_NAME)
    setup_url = _asset_url(setup_asset, tag, SETUP_ASSET_NAME)
    manifest_digest = _digest_from_api(manifest_asset, MANIFEST_ASSET_NAME)
    setup_digest = _digest_from_api(setup_asset, SETUP_ASSET_NAME)

    manifest_bytes = _read_https(
        manifest_url,
        allowed_hosts=GITHUB_DOWNLOAD_HOSTS,
        max_bytes=MAX_MANIFEST_BYTES,
    )
    if hashlib.sha256(manifest_bytes).hexdigest() != manifest_digest:
        raise UpdateError("O SHA-256 do manifesto da release não corresponde ao GitHub.")
    try:
        manifest = json.loads(manifest_bytes)
    except json.JSONDecodeError as error:
        raise UpdateError(f"Manifesto da release inválido: {error}") from error
    if not isinstance(manifest, dict):
        raise UpdateError("O manifesto da release tem um formato inválido.")

    version = manifest.get("version")
    if not isinstance(version, str) or tag != f"v{version}":
        raise UpdateError("A versão do manifesto não corresponde à tag da release.")
    version_tuple(version)
    manifest_assets = manifest.get("assets")
    if not isinstance(manifest_assets, list):
        raise UpdateError("O manifesto não contém a lista de recursos.")
    setup_entries = [
        item
        for item in manifest_assets
        if isinstance(item, dict) and item.get("name") == SETUP_ASSET_NAME
    ]
    if len(setup_entries) != 1:
        raise UpdateError("O manifesto não contém um único PaperPC-Setup.exe.")
    setup_entry = setup_entries[0]
    manifest_setup_digest = setup_entry.get("sha256")
    api_setup_size = setup_asset.get("size") if isinstance(setup_asset, dict) else None
    manifest_setup_size = setup_entry.get("size")
    if (
        not isinstance(manifest_setup_digest, str)
        or manifest_setup_digest.lower() != setup_digest
        or type(api_setup_size) is not int
        or type(manifest_setup_size) is not int
        or api_setup_size != manifest_setup_size
        or api_setup_size <= 0
        or api_setup_size > MAX_SETUP_BYTES
    ):
        raise UpdateError("Os metadados do instalador não passam a validação SHA-256/tamanho.")
    return LatestRelease(version, tag, setup_url, setup_digest, api_setup_size)


def download_setup(release: LatestRelease, cache_dir: Path) -> Path:
    if not _authorized_https_url(release.setup_url, GITHUB_DOWNLOAD_HOSTS):
        raise UpdateError("O URL do instalador não pertence a um domínio de download autorizado.")
    cache_dir.mkdir(parents=True, exist_ok=True)
    destination = cache_dir / f"PaperPC-Setup-{release.version}.exe"
    if destination.is_file():
        if (
            destination.stat().st_size == release.setup_size
            and _sha256_file(destination) == release.setup_sha256
        ):
            return destination

    request = Request(
        release.setup_url,
        headers={
            "Accept": "application/octet-stream",
            "User-Agent": "PaperPC-Setup",
        },
    )
    try:
        response = urlopen(request, timeout=60)
    except (HTTPError, URLError, TimeoutError, OSError) as error:
        raise UpdateError(f"Não foi possível descarregar o novo Setup: {error}") from error
    temporary_path: Path | None = None
    digest = hashlib.sha256()
    total = 0
    try:
        with response:
            if not _authorized_https_url(response.geturl(), GITHUB_DOWNLOAD_HOSTS):
                raise UpdateError("O download do Setup foi redireccionado para um domínio não autorizado.")
            with tempfile.NamedTemporaryFile(
                mode="wb",
                prefix=".PaperPC-Setup-",
                suffix=".part",
                dir=cache_dir,
                delete=False,
            ) as output:
                temporary_path = Path(output.name)
                while chunk := response.read(1024 * 1024):
                    total += len(chunk)
                    if total > release.setup_size or total > MAX_SETUP_BYTES:
                        raise UpdateError("O Setup descarregado excede o tamanho publicado.")
                    digest.update(chunk)
                    output.write(chunk)
                output.flush()
                os.fsync(output.fileno())
        if total != release.setup_size or digest.hexdigest() != release.setup_sha256:
            raise UpdateError("O Setup descarregado não corresponde ao SHA-256 da release.")
        os.replace(temporary_path, destination)
    except OSError as error:
        raise UpdateError(f"Não foi possível guardar o novo Setup: {error}") from error
    finally:
        if temporary_path is not None:
            temporary_path.unlink(missing_ok=True)
    return destination


def _sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def atomic_copy(source: Path, destination: Path) -> None:
    destination.parent.mkdir(parents=True, exist_ok=True)
    temporary: Path | None = None
    try:
        with source.open("rb") as input_file, tempfile.NamedTemporaryFile(
            mode="wb",
            prefix=f".{destination.name}-",
            suffix=".tmp",
            dir=destination.parent,
            delete=False,
        ) as output:
            temporary = Path(output.name)
            shutil.copyfileobj(input_file, output, length=1024 * 1024)
            output.flush()
            os.fsync(output.fileno())
        os.replace(temporary, destination)
    except OSError as error:
        raise UpdateError(
            f"Não foi possível substituir '{destination}': {error}. "
            "Feche o PaperPC e confirme as permissões da pasta."
        ) from error
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def install_payload(
    app_payload: Path,
    install_dir: str | Path,
    version: str,
    *,
    setup_payload: Path | None = None,
    hook_host_payload: Path | None = None,
    state_path: Path | None = None,
) -> Path:
    target_dir = validate_install_dir(install_dir)
    target_dir.mkdir(parents=True, exist_ok=True)
    app_target = target_dir / "PaperPC.exe"
    atomic_copy(app_payload, app_target)

    if hook_host_payload is not None:
        atomic_copy(hook_host_payload, target_dir / "paperpc_hook_host.dll")

    if setup_payload is not None:
        setup_target = target_dir / SETUP_ASSET_NAME
        try:
            same_file = setup_payload.resolve() == setup_target.resolve()
        except OSError:
            same_file = False
        if not same_file:
            atomic_copy(setup_payload, setup_target)

    state = load_install_state(state_path)
    state.update(
        {
            "install_dir": str(target_dir),
            "installed_version": version,
            "installed_at": int(time.time()),
        }
    )
    save_install_state(state, state_path)
    return app_target


def quit_request_path(pid: int) -> Path:
    return user_data_dir() / f"update-quit-{pid}.request"


def update_check_marker_path(pid: int) -> Path:
    return user_data_dir() / f"update-check-{pid}.active"


def create_quit_request(pid: int) -> Path:
    request_path = quit_request_path(pid)
    request_path.parent.mkdir(parents=True, exist_ok=True)
    request_path.write_text(f"{pid}\n", encoding="ascii")
    return request_path


def request_process_close(pid: int, install_dir: str | Path) -> None:
    if os.name != "nt":
        raise UpdateError("A instalação e a actualização automática só estão disponíveis no Windows.")
    expected_path = (validate_install_dir(install_dir) / "PaperPC.exe").resolve()
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    user32 = ctypes.WinDLL("user32", use_last_error=True)
    kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel32.OpenProcess.restype = wintypes.HANDLE
    kernel32.QueryFullProcessImageNameW.argtypes = [
        wintypes.HANDLE,
        wintypes.DWORD,
        wintypes.LPWSTR,
        ctypes.POINTER(wintypes.DWORD),
    ]
    kernel32.QueryFullProcessImageNameW.restype = wintypes.BOOL
    kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel32.CloseHandle.restype = wintypes.BOOL
    user32.GetWindowThreadProcessId.argtypes = [
        wintypes.HWND,
        ctypes.POINTER(wintypes.DWORD),
    ]
    user32.GetWindowThreadProcessId.restype = wintypes.DWORD
    user32.PostMessageW.argtypes = [
        wintypes.HWND,
        wintypes.UINT,
        wintypes.WPARAM,
        wintypes.LPARAM,
    ]
    user32.PostMessageW.restype = wintypes.BOOL
    enum_windows_proc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    user32.EnumWindows.argtypes = [enum_windows_proc, wintypes.LPARAM]
    user32.EnumWindows.restype = wintypes.BOOL
    process = kernel32.OpenProcess(0x1000, False, pid)
    if not process:
        raise UpdateError("O PaperPC já não está em execução.")
    try:
        buffer = ctypes.create_unicode_buffer(32768)
        length = ctypes.c_uint32(len(buffer))
        if not kernel32.QueryFullProcessImageNameW(process, 0, buffer, ctypes.byref(length)):
            raise UpdateError("Não foi possível confirmar o executável PaperPC em execução.")
        actual_path = Path(buffer.value).resolve()
        if os.path.normcase(str(actual_path)) != os.path.normcase(str(expected_path)):
            raise UpdateError("O processo em execução não corresponde à pasta de instalação seleccionada.")
    finally:
        kernel32.CloseHandle(process)

    windows: list[int] = []
    def collect_window(hwnd: int, _: int) -> bool:
        owner_pid = wintypes.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner_pid))
        if owner_pid.value == pid:
            windows.append(int(hwnd))
        return True

    callback = enum_windows_proc(collect_window)
    if not user32.EnumWindows(callback, 0):
        error_code = ctypes.get_last_error()
        raise UpdateError(f"Não foi possível enumerar as janelas do PaperPC (erro {error_code}).")
    if not windows:
        raise UpdateError("Não foi possível localizar a janela do PaperPC para fechar.")
    posted = any(user32.PostMessageW(hwnd, 0x0010, 0, 0) for hwnd in windows)
    if not posted:
        raise UpdateError("Não foi possível pedir ao PaperPC que feche de forma segura.")


def wait_for_process_exit(pid: int, timeout: float = 45.0) -> bool:
    if os.name != "nt":
        raise UpdateError("A instalação e a actualização automática só estão disponíveis no Windows.")
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel32.OpenProcess.restype = wintypes.HANDLE
    kernel32.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
    kernel32.WaitForSingleObject.restype = wintypes.DWORD
    kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel32.CloseHandle.restype = wintypes.BOOL
    process = kernel32.OpenProcess(0x00100000, False, pid)
    if not process:
        return ctypes.get_last_error() == 87
    try:
        result = kernel32.WaitForSingleObject(process, int(timeout * 1000))
        if result == 0:
            return True
        if result == 0x00000102:
            return False
        raise UpdateError("O Windows não conseguiu confirmar o fecho do PaperPC.")
    finally:
        kernel32.CloseHandle(process)
