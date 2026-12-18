#!/usr/bin/env python3
"""Builder completo do PaperPC para pacotes de release do GitHub.

Executa validacao (`cargo fmt`/`cargo test`), compila em release e cria em
`dist/`:

- `dist/x64/` (uso direto local):
  - `PaperPC.exe`
  - `paperpc_hook_host.dll`

- `dist/github/` (artefactos de release):
  - `PaperPC-<versao>-windows-x64-portable.zip` (executavel + README + exemplos + links)
  - `PaperPC-<versao>-source.zip` (codigo-fonte do repositorio + exemplos + links, sem docs)
  - `PaperPC-Setup.exe` (instalador autonomo)
  - `UPDATE.md` (notas de novidades, correcoes, limitacoes e links)
  - `SHA256SUMS.txt`
  - `PaperPC-<versao>-release-notes.md`
  - `latest.json` (metadados/manifest para atualizacoes futuras)

O `builder.bat` cria/usa `.venv` com Python 3.14; `builder.py` instala as
dependências fixadas do Setup antes de empacotar o instalador.
"""

from __future__ import annotations

import argparse
import hashlib
import importlib.metadata
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path

if sys.version_info[:2] != (3, 14):
    raise SystemExit(
        "builder.py tem de ser executado com Python 3.14 (usa builder.bat). "
        f"Versao atual: {sys.version_info.major}.{sys.version_info.minor}"
    )

try:
    import tomllib
except ModuleNotFoundError:  # pragma: no cover
    raise SystemExit("tomllib indisponivel; Python 3.11+ e necessario")


ROOT = Path(__file__).resolve().parent
DIST_DIR = ROOT / "dist"
GITHUB_DIR = DIST_DIR / "github"
X64_DIR = DIST_DIR / "x64"
UPDATE_FILE_NAME = "UPDATE.md"
MOD_CREATOR_DIR = ROOT / "mod-creator"
MOD_CREATOR_FRONTEND = MOD_CREATOR_DIR / "frontend"
MOD_CREATOR_EXTENSION = MOD_CREATOR_DIR / "vscode"
MOD_CREATOR_CONTRACT = MOD_CREATOR_DIR / "webview-ipc-contract"
MOD_CREATOR_COMPILED = ROOT / "target" / "mod-creator-compiled"
PAPERPC_DIR = ROOT / "apps" / "paperpc"
CARGO_TOML = ROOT / "Cargo.toml"
TARGET_EXE = ROOT / "target" / "release" / "paperpc.exe"
TARGET_HOST_DLL = ROOT / "target" / "release" / "paperpc_hook_host.dll"
SETUP_REQUIREMENTS = ROOT / "requirements-setup.txt"
SETUP_APP = ROOT / "setup_app"
SETUP_ICON = ROOT / "Assets" / "PaperPC-32x32.ico"
TOOL_WEBSITE_TXT = "Tool Website.txt"
TOOL_DOCS_WEBSITE_TXT = "Tool Docs Website.txt"
TOOL_WEBSITE_URL = "https://sandbox-duo.github.io/PaperPC/"
TOOL_DOCS_WEBSITE_URL = "https://sandbox-duo.github.io/PaperPC/pt-PT/"
TOOL_DOCS_WEBSITE_EN_URL = "https://sandbox-duo.github.io/PaperPC/en/"


def log(message: str) -> None:
    print(f"[builder] {message}", flush=True)


def run(command: list[str], *, cwd: Path = ROOT, capture: bool = False) -> str:
    log("$ " + " ".join(command))
    completed = subprocess.run(
        command,
        cwd=str(cwd),
        check=False,
        text=True,
        encoding="utf-8",
        errors="replace",
        stdout=subprocess.PIPE if capture else None,
        stderr=subprocess.STDOUT if capture else None,
    )
    if completed.returncode != 0:
        if capture and completed.stdout:
            print(completed.stdout)
        raise SystemExit(f"[builder] comando falhou ({completed.returncode}): {' '.join(command)}")
    return (completed.stdout or "").strip() if capture else ""


def read_version() -> str:
    with CARGO_TOML.open("rb") as handle:
        manifest = tomllib.load(handle)
    version = manifest.get("workspace", {}).get("package", {}).get("version")
    if not isinstance(version, str) or not version.strip():
        raise SystemExit("[builder] nao foi possivel ler a versao do workspace em Cargo.toml")
    return version.strip()


def git_info() -> dict[str, object]:
    def git(*args: str) -> str:
        try:
            return run(["git", *args], capture=True)
        except SystemExit:
            return ""

    commit = git("rev-parse", "HEAD")
    short = git("rev-parse", "--short", "HEAD")
    branch = git("rev-parse", "--abbrev-ref", "HEAD")
    status = git("status", "--porcelain")
    remote = git("remote", "get-url", "origin")
    return {
        "commit": commit,
        "short_commit": short,
        "branch": branch,
        "dirty": bool(status),
        "remote": remote,
    }


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def add_file_to_zip(
    archive: zipfile.ZipFile,
    source: Path,
    arcname: str,
    *,
    compresslevel: int = 9,
) -> None:
    info = zipfile.ZipInfo.from_file(source, arcname)
    info.compress_type = zipfile.ZIP_DEFLATED
    info.compress_level = compresslevel
    with source.open("rb") as src, archive.open(info, "w") as dst:
        shutil.copyfileobj(src, dst, length=1024 * 1024)


def read_update_notes() -> str:
    update_file = ROOT / UPDATE_FILE_NAME
    if not update_file.is_file():
        raise SystemExit(f"[builder] ficheiro de notas de release em falta: {update_file}")
    text = update_file.read_text(encoding="utf-8").strip()
    if not text:
        raise SystemExit(f"[builder] ficheiro de notas de release vazio: {update_file}")
    return text


def validate_update_version(version: str) -> None:
    text = read_update_notes()
    marker = re.search(r"(?m)^\*\*Versão:\*\*\s+`([^`]+)`\s*$", text)
    if marker is None or marker.group(1) != version:
        documented = marker.group(1) if marker else "não indicada"
        raise SystemExit(
            "[builder] a versão documentada em UPDATE.md "
            f"({documented}) não corresponde à versão do pacote ({version})"
        )


def write_bytes_to_zip(archive: zipfile.ZipFile, arcname: str, data: bytes) -> None:
    info = zipfile.ZipInfo(arcname, date_time=time.localtime()[:6])
    info.compress_type = zipfile.ZIP_DEFLATED
    info.compress_level = 9
    archive.writestr(info, data)


def npm_executable() -> str | None:
    return shutil.which("npm.cmd") or shutil.which("npm")


def ensure_npm_dependencies(directory: Path, required_bin: str) -> None:
    npm = npm_executable()
    if not npm:
        raise SystemExit(
            "[builder] Node.js/npm em falta: necessários para compilar o PaperPC Mod Creator"
        )
    bin_dir = directory / "node_modules" / ".bin"
    required = bin_dir / required_bin
    if not required.is_file() and not (bin_dir / f"{required_bin}.cmd").is_file():
        run([npm, "install", "--no-audit", "--no-fund"], cwd=directory)


def build_mod_creator(version: str) -> Path:
    """Compila o frontend (webview) e a extensão VS Code do Mod Creator e
    devolve uma pasta de staging apenas com os artefactos compilados."""
    del version
    if not MOD_CREATOR_FRONTEND.is_dir() or not MOD_CREATOR_EXTENSION.is_dir():
        raise SystemExit("[builder] pasta mod-creator incompleta (frontend/vscode)")
    # Contrato IPC: garantir dist/index.js
    contract_dist = MOD_CREATOR_CONTRACT / "dist" / "index.js"
    if not contract_dist.is_file():
        ensure_npm_dependencies(MOD_CREATOR_CONTRACT, "tsc")
        npm = npm_executable()
        assert npm
        run([npm, "run", "build"], cwd=MOD_CREATOR_CONTRACT)

    ensure_npm_dependencies(MOD_CREATOR_FRONTEND, "cross-env")
    npm = npm_executable()
    assert npm
    log("A compilar frontend do PaperPC Mod Creator (webview)...")
    run([npm, "run", "build-ext"], cwd=MOD_CREATOR_FRONTEND)
    frontend_out = MOD_CREATOR_FRONTEND / "dist" / "apps" / "paperpc-frontend"
    if not (frontend_out / "index.html").is_file():
        raise SystemExit(
            f"[builder] build do frontend não gerou index.html em {frontend_out}"
        )
    webview = MOD_CREATOR_EXTENSION / "webview"
    if webview.exists():
        shutil.rmtree(webview)
    shutil.copytree(frontend_out, webview)

    ensure_npm_dependencies(MOD_CREATOR_EXTENSION, "webpack")
    log("A compilar extensão VS Code do PaperPC Mod Creator...")
    run([npm, "run", "webpack-prod"], cwd=MOD_CREATOR_EXTENSION)
    extension_bundle = MOD_CREATOR_EXTENSION / "dist" / "extension.js"
    if not extension_bundle.is_file():
        raise SystemExit(
            f"[builder] bundle da extensão em falta: {extension_bundle}"
        )

    staging = MOD_CREATOR_COMPILED / "mod-creator" / "vscode"
    if MOD_CREATOR_COMPILED.exists():
        shutil.rmtree(MOD_CREATOR_COMPILED)
    staging.mkdir(parents=True, exist_ok=True)
    for name in ["package.json", "package.nls.json"]:
        source = MOD_CREATOR_EXTENSION / name
        if source.is_file():
            shutil.copy2(source, staging / name)
    (staging / "dist").mkdir(parents=True, exist_ok=True)
    shutil.copy2(extension_bundle, staging / "dist" / "extension.js")
    for folder in ["assets", "files", "syntaxes", "webview"]:
        source = MOD_CREATOR_EXTENSION / folder
        if source.is_dir():
            shutil.copytree(source, staging / folder)
    log(f"PaperPC Mod Creator compilado: {staging.relative_to(ROOT)}")
    return MOD_CREATOR_COMPILED


def add_compiled_mod_creator(
    archive: zipfile.ZipFile, prefix: str, compiled: Path | None, entries: list[str]
) -> None:
    if compiled is None or not compiled.is_dir():
        return
    for path in sorted(compiled.rglob("*")):
        if not path.is_file():
            continue
        relative = path.relative_to(compiled).as_posix()
        add_file_to_zip(archive, path, f"{prefix}/{relative}")
        entries.append(relative)


def copy_compiled_mod_creator(destination: Path, compiled: Path | None) -> None:
    if compiled is None or not compiled.is_dir():
        return
    target = destination / "mod-creator"
    if target.exists():
        shutil.rmtree(target)
    shutil.copytree(compiled / "mod-creator", target)


def create_portable_zip(
    version: str, output: Path, setup_exe: Path, compiled_mod_creator: Path | None = None
) -> list[str]:
    read_update_notes()
    prefix = f"PaperPC-{version}-windows-x64"
    entries: list[str] = []
    readme = f"""PaperPC {version} (Windows x64 portatil)
=========================================

1. Extrai este ZIP para uma pasta, por exemplo C:\\PaperPC.
2. Executa PaperPC.exe (nao abre janela de consola).
3. A bandeja permite reabrir a janela e sair. System Tray/Auto Run/Start Minimized
   podem ser configurados na pagina Configuracao.
4. Wallpapers em pasta/imagem/MP4 e efeitos WGSL estao na aba Wallpapers.
5. O botao 'Criar um mod' abre o PaperPC Mod Creator (VS Code, incluido em mod-creator/vscode compilado).
6. O PaperPC-Setup.exe permite instalar e verificar atualizacoes estaveis.
6. UPDATE.md contem as novidades, correcoes, limitacoes e ligacoes do projeto.
7. Links do website e da documentacao: Tool Website.txt e Tool Docs Website.txt.

Requisitos: Windows 10/11 x64 com WebView2 Runtime (Notchtiva/
WindowsNoBarHelper), Windows Media Foundation e Media Feature Pack para MP4.
O RePKG nao esta incluido; e opcional e instalado localmente pelo utilizador.
Os shaders .dxs/cenas proprietarias do Wallpaper Engine nao sao suportados.

Para instalar, executa PaperPC-Setup.exe; o caminho escolhido e lembrado e as
definicoes/personalizacoes em %APPDATA% nao sao removidas nas atualizacoes.
Para auto-arranque usa a opcao Auto Run na UI (regista HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run).
"""
    with zipfile.ZipFile(output, "w", allowZip64=True) as archive:
        add_file_to_zip(archive, TARGET_EXE, f"{prefix}/PaperPC.exe")
        add_file_to_zip(archive, TARGET_HOST_DLL, f"{prefix}/paperpc_hook_host.dll")
        add_file_to_zip(archive, setup_exe, f"{prefix}/PaperPC-Setup.exe")
        add_file_to_zip(
            archive, ROOT / UPDATE_FILE_NAME, f"{prefix}/{UPDATE_FILE_NAME}"
        )
        entries.append(UPDATE_FILE_NAME)
        write_bytes_to_zip(archive, f"{prefix}/LEIA-ME.txt", readme.encode("utf-8"))
        entries.append("LEIA-ME.txt")
        write_bytes_to_zip(
            archive,
            f"{prefix}/{TOOL_WEBSITE_TXT}",
            (TOOL_WEBSITE_URL + "\n").encode("utf-8"),
        )
        entries.append(TOOL_WEBSITE_TXT)
        docs_links = f"{TOOL_DOCS_WEBSITE_URL}\n{TOOL_DOCS_WEBSITE_EN_URL}\n"
        write_bytes_to_zip(
            archive,
            f"{prefix}/{TOOL_DOCS_WEBSITE_TXT}",
            docs_links.encode("utf-8"),
        )
        entries.append(TOOL_DOCS_WEBSITE_TXT)
        for relative in ["README.md", "crates/notchtiva-embedded/SOURCE-NOTICE.md"]:
            source = ROOT / relative
            if source.is_file():
                target_name = (
                    "NOTCHTIVA-SOURCE-NOTICE.md"
                    if relative.endswith("SOURCE-NOTICE.md")
                    else relative
                )
                add_file_to_zip(archive, source, f"{prefix}/{target_name}")
                entries.append(target_name)
        # Apenas artefactos compilados: PaperPC.exe, DLL, Setup e o Mod
        # Creator compilado (dist/extension.js + webview build). Sem fontes.
        add_compiled_mod_creator(archive, prefix, compiled_mod_creator, entries)
    log(f"Pacote portatil criado: {output.name} ({len(entries)} ficheiros)")
    return entries


def repo_files() -> list[Path]:
    """Lista ficheiros do projeto (inclui alteracoes ainda nao commitadas)."""
    output = run(["git", "ls-files", "--cached", "--others", "--exclude-standard"], capture=True)
    files: list[Path] = []
    for line in output.splitlines():
        line = line.strip()
        if not line:
            continue
        path = ROOT / Path(line)
        if not path.is_file():
            continue
        rel = path.relative_to(ROOT).as_posix()
        if rel.startswith((".git/", "target/", ".venv/", "dist/", "docs/")):
            continue
        if rel in {"AGENTS.md", "TODOS_PRINCIPIOS.md", "PaperPC.md"}:
            continue
        if "/node_modules/" in rel:
            continue
        files.append(path)
    return sorted(set(files))


def create_source_zip(version: str, output: Path) -> int:
    read_update_notes()
    prefix = f"PaperPC-{version}"
    files = [
        path
        for path in repo_files()
        if path.relative_to(ROOT).as_posix() != UPDATE_FILE_NAME
    ]
    with zipfile.ZipFile(output, "w", allowZip64=True) as archive:
        for path in files:
            rel = path.relative_to(ROOT).as_posix()
            add_file_to_zip(archive, path, f"{prefix}/{rel}")
        add_file_to_zip(
            archive, ROOT / UPDATE_FILE_NAME, f"{prefix}/{UPDATE_FILE_NAME}"
        )
        write_bytes_to_zip(
            archive,
            f"{prefix}/{TOOL_WEBSITE_TXT}",
            (TOOL_WEBSITE_URL + "\n").encode("utf-8"),
        )
        docs_links = f"{TOOL_DOCS_WEBSITE_URL}\n{TOOL_DOCS_WEBSITE_EN_URL}\n"
        write_bytes_to_zip(
            archive,
            f"{prefix}/{TOOL_DOCS_WEBSITE_TXT}",
            docs_links.encode("utf-8"),
        )
    total = len(files) + 3
    log(f"Pacote de codigo-fonte criado: {output.name} ({total} ficheiros)")
    return total


def create_release_notes(
    version: str,
    git: dict[str, object],
    assets: list[dict[str, object]],
    output: Path,
) -> None:
    update_notes = read_update_notes()
    asset_lines = "\n".join(
        f"- `{asset['name']}` ({asset['size']} bytes, SHA256 `{asset['sha256']}`)"
        for asset in assets
    )
    text = f"""{update_notes}

## Build

Versão: `{version}` · Python `{sys.version.split()[0]}`

Branch: `{git.get('branch') or 'desconhecida'}` · commit `{git.get('short_commit') or '?'}`

## Artefactos desta release
{asset_lines}

## Build e verificacao
- `cargo fmt --all -- --check`
- `cargo test --workspace`
- `cargo build --release -p paperpc`

"""
    output.write_text(text, encoding="utf-8")
    log(f"Notas de release criadas: {output.name}")


def write_checksums(output_dir: Path) -> None:
    sums_path = output_dir / "SHA256SUMS.txt"
    lines: list[str] = []
    for path in sorted(output_dir.iterdir()):
        if not path.is_file() or path.name == "SHA256SUMS.txt":
            continue
        lines.append(f"{sha256_file(path)}  {path.name}")
    sums_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    log(f"Checksums criados: {sums_path.name}")


def ensure_setup_requirements() -> None:
    requirements = [
        line.strip()
        for line in SETUP_REQUIREMENTS.read_text(encoding="utf-8").splitlines()
        if line.strip() and not line.lstrip().startswith("#")
    ]
    missing: list[str] = []
    for requirement in requirements:
        package, separator, required_version = requirement.partition("==")
        if not separator:
            raise SystemExit(f"[builder] requisito do Setup sem versão fixa: {requirement}")
        try:
            installed_version = importlib.metadata.version(package)
        except importlib.metadata.PackageNotFoundError:
            missing.append(requirement)
            continue
        if installed_version != required_version:
            missing.append(requirement)
    if missing:
        run([sys.executable, "-m", "pip", "install", "-r", str(SETUP_REQUIREMENTS)])


def build_setup(version: str, output_dir: Path) -> Path:
    if not SETUP_ICON.is_file():
        raise SystemExit(f"[builder] icone oficial em falta: {SETUP_ICON}")
    setup_temp_root = ROOT / "target"
    setup_temp_root.mkdir(parents=True, exist_ok=True)
    setup_exe = output_dir / "PaperPC-Setup.exe"
    with tempfile.TemporaryDirectory(
        prefix="paperpc-setup-build-", dir=setup_temp_root
    ) as temporary_dir:
        setup_build_dir = Path(temporary_dir)
        build_info = setup_build_dir / "build-info.json"
        build_info.write_text(json.dumps({"version": version}) + "\n", encoding="utf-8")
        command = [
            sys.executable,
            "-m",
            "PyInstaller",
            "--noconfirm",
            "--onefile",
            "--windowed",
            "--name",
            "PaperPC-Setup",
            "--icon",
            str(SETUP_ICON),
            "--distpath",
            str(output_dir),
            "--workpath",
            str(setup_build_dir / "work"),
            "--specpath",
            str(setup_build_dir),
            "--collect-all",
            "webview",
            "--add-data",
            f"{TARGET_EXE};.",
            "--add-data",
            f"{TARGET_HOST_DLL};.",
            "--add-data",
            f"{SETUP_APP / 'index.html'};setup_app",
            "--add-data",
            f"{SETUP_ICON};.",
            "--add-data",
            f"{build_info};.",
            "--hidden-import",
            "webview.platforms.edgechromium",
            "--hidden-import",
            "webview.platforms.winforms",
            str(SETUP_APP / "main.py"),
        ]
        run(command)
    if not setup_exe.is_file():
        raise SystemExit(f"[builder] PyInstaller não criou o instalador esperado: {setup_exe}")
    log(f"Setup autonomo criado: {setup_exe.name}")
    return setup_exe


def build_packages(
    version: str, output_dir: Path, x64_dir: Path, compiled_mod_creator: Path | None = None
) -> None:
    output_dir = output_dir.resolve()
    x64_dir = x64_dir.resolve()
    validate_update_version(version)

    for target in (output_dir, x64_dir):
        if target.exists():
            shutil.rmtree(target)
        target.mkdir(parents=True, exist_ok=True)

    ensure_setup_requirements()
    if compiled_mod_creator is None:
        candidate = ROOT / "target" / "mod-creator-compiled"
        if candidate.is_dir():
            compiled_mod_creator = candidate
    setup_exe = build_setup(version, output_dir)

    portable = output_dir / f"PaperPC-{version}-windows-x64-portable.zip"
    create_portable_zip(version, portable, setup_exe, compiled_mod_creator)

    source = output_dir / f"PaperPC-{version}-source.zip"
    create_source_zip(version, source)
    update_copy = output_dir / UPDATE_FILE_NAME
    shutil.copy2(ROOT / UPDATE_FILE_NAME, update_copy)

    # Pasta x64: app normal + DLL do hooking, prontos a usar localmente
    raw_exe = x64_dir / "PaperPC.exe"
    shutil.copy2(TARGET_EXE, raw_exe)
    raw_host = x64_dir / "paperpc_hook_host.dll"
    shutil.copy2(TARGET_HOST_DLL, raw_host)
    copy_compiled_mod_creator(x64_dir, compiled_mod_creator)

    git = git_info()
    generated_at = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    rustc = ""
    try:
        rustc = run(["rustc", "--version"], capture=True)
    except SystemExit:
        rustc = "desconhecido"

    # Apenas o que vai para GitHub Releases (o exe/dll isolados ficam em dist/x64)
    asset_paths = [portable, source, setup_exe, update_copy]
    assets = [
        {
            "name": path.name,
            "size": path.stat().st_size,
            "sha256": sha256_file(path),
        }
        for path in asset_paths
    ]

    manifest = {
        "name": "PaperPC",
        "version": version,
        "tag": f"v{version}",
        "generated_at": generated_at,
        "python": sys.version.split()[0],
        "rustc": rustc,
        "branch": git.get("branch"),
        "commit": git.get("commit"),
        "short_commit": git.get("short_commit"),
        "dirty": git.get("dirty"),
        "remote": git.get("remote"),
        "assets": assets,
    }
    manifest_path = output_dir / "latest.json"
    manifest_path.write_text(
        json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    log(f"Manifest criado: {manifest_path.name}")

    create_release_notes(
        version, git, assets, output_dir / f"PaperPC-{version}-release-notes.md"
    )
    write_checksums(output_dir)

    log("Pacotes GitHub completos:")
    for path in sorted(output_dir.iterdir()):
        if path.is_file():
            display_path = path.relative_to(ROOT) if path.is_relative_to(ROOT) else path
            log(f"  - {display_path} ({path.stat().st_size / 1024:.1f} KiB)")

    log("Executaveis x64 prontos a usar:")
    for path in sorted(x64_dir.iterdir()):
        if path.is_file():
            display_path = path.relative_to(ROOT) if path.is_relative_to(ROOT) else path
            log(f"  - {display_path} ({path.stat().st_size / 1024:.1f} KiB)")


def clean_project_python_caches() -> None:
    excluded_directories = {".git", ".venv", "target", "dist", "node_modules"}
    removed = 0
    for current, directories, filenames in os.walk(ROOT):
        directories[:] = [
            directory for directory in directories if directory not in excluded_directories
        ]
        cache_directory = Path(current) / "__pycache__"
        if cache_directory.is_dir():
            shutil.rmtree(cache_directory)
            directories[:] = [
                directory for directory in directories if directory != "__pycache__"
            ]
            removed += 1
        for filename in filenames:
            if filename.endswith(".pyc"):
                (Path(current) / filename).unlink()
                removed += 1
    if removed:
        log(f"Caches Python do projeto removidas: {removed}")


def _main() -> int:
    parser = argparse.ArgumentParser(description="Builder de pacotes GitHub do PaperPC")
    parser.add_argument("--skip-tests", action="store_true", help="nao correr cargo test")
    parser.add_argument(
        "--skip-build", action="store_true", help="nao compilar release (reutiliza exe)"
    )
    parser.add_argument("--skip-fmt", action="store_true", help="nao correr cargo fmt --check")
    parser.add_argument(
        "--output-dir",
        type=Path,
        default=GITHUB_DIR,
        help=f"pasta de saida GitHub (por omissao: {GITHUB_DIR})",
    )
    parser.add_argument(
        "--x64-dir",
        type=Path,
        default=X64_DIR,
        help=f"pasta de saida x64 (por omissao: {X64_DIR})",
    )
    parser.add_argument(
        "--version",
        help="versao a usar no nome dos pacotes (por omissao: Cargo.toml)",
    )
    args = parser.parse_args()

    if sys.platform != "win32":
        raise SystemExit(
            "[builder] este builder gera pacotes Windows x64 e deve correr no Windows"
        )

    log(f"Python: {sys.executable} ({sys.version.split()[0]})")
    log(f"Projeto: {ROOT}")
    version = args.version or read_version()
    log(f"Versao: {version}")

    if not args.skip_fmt:
        run(["cargo", "fmt", "--all", "--", "--check"])
    if not args.skip_tests:
        run([sys.executable, "-m", "unittest", "discover", "-s", "tests", "-p", "test_*.py"])
        run(["cargo", "test", "--workspace"])
    compiled_mod_creator: Path | None = MOD_CREATOR_COMPILED if MOD_CREATOR_COMPILED.is_dir() else None
    if not args.skip_build:
        run(["cargo", "build", "--release", "--workspace"])
        compiled_mod_creator = build_mod_creator(version)

    if not TARGET_EXE.is_file():
        raise SystemExit(
            f"[builder] executavel release em falta: {TARGET_EXE}. "
            "Corre `cargo build --release -p paperpc -p paperpc-hook-host` ou remove --skip-build."
        )
    if not TARGET_HOST_DLL.is_file():
        raise SystemExit(
            f"[builder] DLL do motor em falta: {TARGET_HOST_DLL}. "
            "Corre `cargo build --release -p paperpc -p paperpc-hook-host` ou remove --skip-build."
        )

    build_packages(version, args.output_dir, args.x64_dir, compiled_mod_creator)
    log("Concluido.")
    return 0


def main() -> int:
    try:
        return _main()
    finally:
        clean_project_python_caches()


if __name__ == "__main__":
    raise SystemExit(main())