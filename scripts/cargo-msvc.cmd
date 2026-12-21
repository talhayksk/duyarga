@echo off
rem Runs cargo with the MSVC toolchain and the VS 2019 Build Tools environment.
rem Usage: scripts\cargo-msvc.cmd test --workspace
setlocal
set "VCVARS="
for %%P in (
  "C:\Program Files (x86)\Microsoft Visual Studio\2019\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
  "C:\Program Files\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
  "C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat"
) do if not defined VCVARS if exist %%P set "VCVARS=%%~P"
if defined VCVARS call "%VCVARS%" >nul 2>&1
cargo +stable-x86_64-pc-windows-msvc %*
exit /b %ERRORLEVEL%
