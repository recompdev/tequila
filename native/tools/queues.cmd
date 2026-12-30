@echo off
setlocal
cd /d "%~dp0"
if not exist "tequila-launcher.exe" exit /b 2
if not exist "native\tequila_native.dll" exit /b 3
set "LARP_PC_QUEUE_BOOST=1"
set "LARP_PC_NATIVE_FAST=1"
set "LARP_PC_NATIVE_FEED=1"
set "LARP_PC_NATIVE_NEXT=1"
if not defined LARP_PC_TRACE_BATCH set "LARP_PC_TRACE_BATCH=1"
set "LARP_PC_QUEUE_METRICS=0"
set "LARP_PC_BUFFER_PROFILE=0"
set "LARP_PC_BATCH_WHOLE=0"
set "LARP_PC_RT_ASYNC_BUILD=1"
set "LARP_PC_ASYNC_POLICY=1"
set "LARP_SL_REFLEX_SLEEP=auto"
set "LARP_PC_RENDER_TIMES=0"
set "LARP_PC_RENDER_TIMELINE="
set "LARP_TICK_HOLD_TIMES="
set "LARP_LIGHTING_PROF=0"
set "LARP_LIGHTING_SPLIT="
set "LARP_PC_BESIDE="
set "runid=%RANDOM%-%RANDOM%"
if /i "%~1"=="control" goto control
if /i "%~1"=="trace-control" goto control
if /i "%~1"=="previous" goto previous
if /i "%~1"=="trace-previous" goto previous
if /i "%~1"=="fast" goto fast
if /i "%~1"=="trace-fast" goto fast
if /i "%~1"=="fast-off" goto old
if /i "%~1"=="trace-fast-off" goto old
if /i "%~1"=="driver" goto driver
if /i "%~1"=="trace-driver" goto driver
if /i "%~1"=="trace" goto trace
if /i "%~1"=="boost" goto launch
goto variants
:previous
  set "LARP_PC_NATIVE_NEXT=0"
  if /i "%~1"=="previous" goto launch
  goto trace
:fast
  set "LARP_PC_NATIVE_FEED=0"
  if /i "%~1"=="fast" goto launch
  goto trace
:old
  set "LARP_PC_NATIVE_FAST=0"
  set "LARP_PC_NATIVE_FEED=0"
  if /i "%~1"=="fast-off" goto launch
  goto trace
:driver
  set "LARP_PC_FEED_MFG=0"
  if /i "%~1"=="driver" goto launch
  goto trace
:control
  set "LARP_PC_QUEUE_BOOST=0"
  set "LARP_PC_NATIVE_FAST=0"
  set "LARP_PC_NATIVE_FEED=0"
  set "LARP_PC_RT_ASYNC_BUILD=0"
  if /i "%~1"=="control" goto launch
:trace
  set "LARP_PC_QUEUE_METRICS=1"
  set "LARP_PC_BUFFER_PROFILE=1"
  set "LARP_PC_RENDER_TIMES=1"
  set "LARP_LIGHTING_PROF=1"
  set "LARP_PC_RENDER_TIMELINE=%~dp0logs\%runid%"
  set "LARP_TICK_HOLD_TIMES=%~dp0logs\%runid%.txt"
  goto launch
:variants
if /i "%~1"=="hold" (
  set "LARP_SL_REFLEX_SLEEP=hold"
) else if /i "%~1"=="compute" (
  set "LARP_PC_NATIVE_FAST=0"
  set "LARP_PC_NATIVE_FEED=0"
  set "LARP_PC_RT_ASYNC_BUILD=0"
) else if /i "%~1"=="triple" (
  set "LARP_SL_BUFFERS=3"
) else if /i "%~1"=="batch" (
  set "LARP_PC_BATCH_WHOLE=1"
) else (
  echo Usage: queues.cmd boost ^| trace ^| previous ^| trace-previous ^| fast ^| trace-fast ^| driver ^| trace-driver ^| fast-off ^| trace-fast-off ^| trace-control ^| control ^| compute ^| hold ^| triple ^| batch
  exit /b 1
)
:launch
if "%LARP_PC_NATIVE_FEED%"=="0" set "LARP_PC_NATIVE_NEXT=0"
if /i "%~2"=="check" (
  echo %~1 feed=%LARP_PC_NATIVE_FEED% next=%LARP_PC_NATIVE_NEXT% fast=%LARP_PC_NATIVE_FAST% async=%LARP_PC_QUEUE_BOOST% rt=%LARP_PC_RT_ASYNC_BUILD% metrics=%LARP_PC_QUEUE_METRICS% buffers=%LARP_PC_BUFFER_PROFILE% timestamps=%LARP_PC_RENDER_TIMES% batch=%LARP_PC_BATCH_WHOLE% lighting=%LARP_LIGHTING_PROF% reflex=%LARP_SL_REFLEX_SLEEP% mfg_override=%LARP_PC_FEED_MFG% trace_batch=%LARP_PC_TRACE_BATCH%
  exit /b 0
)
if not exist logs mkdir logs
if exist logs\tequila-native.log copy /y logs\tequila-native.log "logs\before-%runid%.log" >nul
>>logs\queue-profiles.txt echo %date% %time% %~1 %runid% next=%LARP_PC_NATIVE_NEXT% feed=%LARP_PC_NATIVE_FEED% trace_batch=%LARP_PC_TRACE_BATCH%
if exist "%ProgramFiles%\nodejs\node.exe" if exist "%~dp0queue-monitor.cjs" (
  "%ProgramFiles%\nodejs\node.exe" "%~dp0queue-monitor.cjs" %runid%
  exit /b
)
start "" "%~dp0tequila-launcher.exe"
