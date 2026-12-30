# Native rendering profiles on Windows

The profiles in [queues.cmd](../tools/queues.cmd) let you compare recording, submission and upload policies with one Native build. They only set environment variables for the launcher and its children. The steady indirect light setting is independent of the profiles.

## Run a comparison

1. Copy `native/tools/queues.cmd` beside `tequila-launcher.exe` in a Windows build that includes the matching `native/tequila_native.dll`. Select **Native** in the launcher.
2. Close any existing launcher before switching profiles. Run `queues.cmd boost check` to print the switches without starting the launcher.
3. Use `queues.cmd boost` and `queues.cmd previous` on separate launches to measure the incremental effect of Next. Keep the same save, camera, settings, driver and frame generation mode. Warm the pipeline cache for each setup. Compare several alternating runs because traffic and streaming change even with a stationary camera.
4. Use `queues.cmd trace` or `queues.cmd trace-previous` for diagnosis. Detailed tracing adds CPU and GPU work, so use the corresponding non-trace profiles for throughput comparisons.

| Command | Queue boost and async RT builds | Fast | Feed | Next |
|---|---|---|---|---|
| `queues.cmd control` | Off | Off | Off | Off |
| `queues.cmd fast` | On | On | Off | Off |
| `queues.cmd previous` | On | On | On | Off |
| `queues.cmd boost` | On | On | On | On |

`control` keeps the shared code changes and your GI selection. For a comparison with an unmodified build, use a separate checkout of the base revision.

## What the switches change

- `LARP_PC_QUEUE_BOOST=1` lets the session use automatic async compute when the saved setting is off. It leaves the saved value intact. `LARP_PC_RT_ASYNC_BUILD=1` requests async ray structure builds where supported.
- `LARP_PC_NATIVE_FAST=1` enables the mapping completion shortcut, texture notifications, read handoff and additional descriptor reuse. Every mapping producer must publish its pending fence value before releasing the producer lock.
- `LARP_PC_NATIVE_FEED=1` enables early submission of a ready prefix, recording order changes and the paired HDR output path where applicable.
- `LARP_PC_NATIVE_NEXT=1` requires Feed. It enables phase-aware lighting scheduling, changed-page uploads for eligible persistent buffers and a restricted optimization for depth-only NVIDIA mesh programs.
- `LARP_PC_TRACE_BATCH=1` groups direct-queue timestamp resolves when tracing. It does not enable profiling by itself.

Use the launcher's steady indirect light setting to test the GI changes. The in-game `steady_indirect_light` setting takes precedence over `LARP_STEADY_INDIRECT_LIGHT` when present. Keep the same choice across profiles.

## Optional diagnostics

For NVIDIA sampling, copy [queue-monitor.cjs](../tools/queue-monitor.cjs) next to the command file. With Node.js in its standard Windows location and `nvidia-smi` available, this writes device-wide readings every 500 ms during the launcher session, including non-trace profiles. Omit the monitor file to skip sampling. Other GPU clients can affect those readings.

Trace files are under `logs` in the build directory. Run [audit-native-feed.cjs](../tools/audit-native-feed.cjs) with the trace directory and the first and last timeline file numbers. Optionally pass the first and last tick IDs. Keep the matching tick file next to the directory, for example `logs/run.txt` alongside `logs/run/`. The report aligns intervals without treating CPU and GPU timestamp origins as identical.
