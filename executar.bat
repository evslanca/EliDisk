@echo off
setlocal
pushd "%~dp0"

where cargo >nul 2>&1
if errorlevel 1 goto run_prebuilt

echo Iniciando o EliDisk em modo release...
cargo build --release --locked
set "APP_EXIT=%ERRORLEVEL%"
if not "%APP_EXIT%"=="0" (
    echo.
    echo Falha ao compilar o EliDisk. Codigo %APP_EXIT%.
    popd
    pause
    exit /b %APP_EXIT%
)
set "APP_EXE=%~dp0target\release\elidisk.exe"
if not exist "%APP_EXE%" goto missing_app
goto launch_app

:run_prebuilt
set "APP_EXE=%~dp0dist\EliDisk.exe"
if not exist "%APP_EXE%" set "APP_EXE=%~dp0target\release\elidisk.exe"
if not exist "%APP_EXE%" set "APP_EXE=%~dp0EliDisk-Portable\EliDisk.exe"
if not exist "%APP_EXE%" goto missing_app

echo Cargo nao encontrado. Abrindo o executavel pre-compilado:
echo %APP_EXE%
goto launch_app

:launch_app
start "" "%APP_EXE%" %*
set "APP_EXIT=%ERRORLEVEL%"
popd
if not "%APP_EXIT%"=="0" goto launch_failed
exit /b 0

:launch_failed
echo Nao foi possivel abrir o EliDisk. Codigo %APP_EXIT%.
pause
exit /b %APP_EXIT%

:missing_app
echo Nao encontrei Cargo nem um executavel pre-compilado do EliDisk.
echo Instale Rust/Cargo ou execute empacotar.ps1 para gerar a distribuicao.
popd
pause
exit /b 9009
