@echo off
rem Runs cargo with the MSVC toolchain and the Visual Studio Build Tools environment.
rem Usage: scripts\cargo-msvc.cmd test --workspace
rem        scripts\cargo-msvc.cmd build -p duyarga-app
rem Prefer this script on a machine without a Developer prompt: it loads
rem vcvars64.bat for the Visual Studio installation that has the C++ build
rem tools (found with vswhere, with fixed paths as a fallback), then runs
rem `cargo +stable-x86_64-pc-windows-msvc` with the given arguments.
setlocal
set "VCVARS="
set "VSINSTALL="
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
if exist "%VSWHERE%" for /f "usebackq delims=" %%I in (`"%VSWHERE%" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VSINSTALL=%%I"
if defined VSINSTALL if exist "%VSINSTALL%\VC\Auxiliary\Build\vcvars64.bat" set "VCVARS=%VSINSTALL%\VC\Auxiliary\Build\vcvars64.bat"
if not defined VCVARS for %%P in (
  "C:\Program Files (x86)\Microsoft Visual Studio\2019\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
  "C:\Program Files\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
  "C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat"
  "C:\Program Files\Microsoft Visual Studio\2022\Professional\VC\Auxiliary\Build\vcvars64.bat"
  "C:\Program Files\Microsoft Visual Studio\2022\Enterprise\VC\Auxiliary\Build\vcvars64.bat"
) do if not defined VCVARS if exist %%P set "VCVARS=%%~P"
if defined VCVARS call "%VCVARS%" >nul 2>&1
cargo +stable-x86_64-pc-windows-msvc %*
exit /b %ERRORLEVEL%
