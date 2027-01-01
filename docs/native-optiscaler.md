# Native OptiScaler and optional providers

Enable **OptiScaler + dlssg-to-xefg MFG** for the Native engine and install the
OptiScaler, dlssg-to-xefg and XeSS runtimes in the launcher. Install Streamline
for the Streamline path. Select DLSS frame generation in the game and choose a
multiplier. Native keeps the engine's choice of Streamline or direct NGX. On
Auto, the engine can fall back to direct NGX if Streamline is unavailable.

The launcher owns the proxy and its marked helpers under `native/`. Native
uses the game's DLSS-G request on supported vendors. It sets `FGInput=nvngxfg`,
`FGOutput=auto` and `FGNvngxReplacement=dlssg-to-xefg`. DXGI spoofing stays
off. The adapter used for shader preparation and the pipeline cache stays the
same. Classic retains its existing input selection.

## Optional providers

Use the three separate entries in **Runtimes** to install, repair, update or
disable each provider. Installation downloads third-party code from the
provider's GitHub releases. These downloads are optional. Inspect the provider
and its hardware requirements before installing. The launcher checks SHA-256
and stages the selected files. Disabling an entry renames its ASI and keeps
its data and settings. Restart the game after changing installed providers.

| Provider | ASI under `native/OptiScaler/plugins/` | Data under `native/` |
| --- | --- | --- |
| [OpenSR](https://github.com/TheAutomatic/OpenSR-ACO) | `opensr-amd.asi` | `opensr-amd/` |
| [OtterRR](https://github.com/TheAutomatic/OtterRR) | `OtterRR.asi` | `OtterRR/` and `OtterRR.ini` |
| [DLSSNR-AMD](https://github.com/TheAutomatic/DLSSNR-AMD) | `dlssnr-amd.asi` | `dlssnr-amd/` and `dlssnr-amd.ini` |

- Use DLSS upscaling for OpenSR and enable ray reconstruction for OtterRR.
  The launcher checks capabilities on the selected adapter before offering
  the additional ray tracing options. A Vulkan capability check for OtterRR
  does not change the game's D3D12 renderer.
- An explicit FSR choice selects the FFX output even without OpenSR. Restart
  after changing the game's upscaler so that the host can apply its selection.
- On Radeon with the NR ASI installed and enabled, the in-game neural rendering
  switch and NR Control share `[RenoDX] NeuralUplift` in `dlssnr-amd.ini`.
  Turning off inference leaves the plugin loaded. Its layers and reuse interval
  remain under plugin control. Existing model files stay in place on launch.

## Checking frame pacing

For an enabled NR Present layer with Streamline generating frames, Native
waits for the submitted picture and HUD-less input before Present. The wait is
bounded at 50 ms and stops after three consecutive timeouts or a device error.
The game's normal frame generation pause and restart logic still applies.

Look for `NR Present sync: on` in the Native log. To compare with the wait
disabled, add `TEQUILA_NR_PRESENT_SYNC=0` in the launcher's debug variables
and restart. Remove the variable to restore automatic selection. A wait can
reduce CPU/GPU overlap. The reported wait time measures input readiness and
does not measure NR inference time.
