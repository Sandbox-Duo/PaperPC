@echo off
setlocal EnableExtensions
cd /d "%~dp0"

set "PYEXE="
for /f "delims=" %%i in ('py -3.14 -c "import sys; print(sys.executable)" 2^>nul') do set "PYEXE=%%i"
if not defined PYEXE if exist "C:\Python314\python.exe" set "PYEXE=C:\Python314\python.exe"
if not defined PYEXE (
  echo [builder] Python 3.14 nao encontrado. Instala Python 3.14 ou ajusta o caminho neste .bat.
  exit /b 1
)

if not exist ".venv\Scripts\python.exe" (
  echo [builder] A criar .venv com "%PYEXE%" ...
  "%PYEXE%" -m venv .venv
  if errorlevel 1 (
    echo [builder] Falha ao criar .venv.
    exit /b 1
  )
) else (
  ".venv\Scripts\python.exe" -c "import sys; raise SystemExit(0 if sys.version_info[:2]==(3,14) else 1)" >nul 2>nul
  if errorlevel 1 (
    echo [builder] .venv existente nao usa Python 3.14; a recriar ...
    rmdir /s /q .venv
    "%PYEXE%" -m venv .venv
    if errorlevel 1 (
      echo [builder] Falha ao recriar .venv.
      exit /b 1
    )
  )
)

".venv\Scripts\python.exe" builder.py %*
exit /b %ERRORLEVEL%
