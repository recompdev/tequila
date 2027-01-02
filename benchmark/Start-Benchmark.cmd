@echo off
rem Double-click for the menu. Or directly: Start-Benchmark.cmd short NAME --ini upscaler_mode=performance
pushd "%~dp0bench"
set PYTHONUTF8=1
set "PY=python"
%PY% -c "import sys, PIL; assert sys.version_info >= (3, 10)" 2>nul || set "PY=py -3"
%PY% -c "import sys, PIL; assert sys.version_info >= (3, 10)" 2>nul || (
  echo Python 3.10 or newer with Pillow is needed. Install Python from https://python.org, then: python -m pip install pillow
  pause
  exit /b 1
)
if not "%~1"=="" goto args
title Tequila Benchmark
%PY% run.py --menu
echo.
pause
exit /b
:args
set "FIRST=%~1"
if "%FIRST:~0,1%"=="-" goto options
%PY% run.py --scene %*
exit /b %errorlevel%
:options
%PY% run.py %*
