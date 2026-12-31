# DualShock 4 sound over Bluetooth (experiment)

Plays the sounds the game has for the controller's speaker (phone, menus, police radio) on a DualShock 4 connected
over Bluetooth. Nothing else of the game's sound goes there. **Off by default.** On a DualShock 4 v2
(CUH-ZCT2) the speaker played, and rumble worked at the same time. A v1 (CUH-ZCT1), a headset in the jack, and the other steps below
still need testers.

## Turn it on

You need the native version, Windows 10 or 11, and a Sony DualShock 4 paired in Windows: v1 (CUH-ZCT1, `054C:05C4`)
or v2 (CUH-ZCT2, `054C:09CC`). Close DS4Windows, DS4 Sound Link and Steam Input for the game, unplug the controller's
cable and disconnect any DualSense.

In the launcher's Debug tab, or in the environment Tequila starts with, set:

| Variable | Value |
| --- | --- |
| `LARP_DS4_BT_AUDIO` | `speaker` for the controller's speaker, `headset` for a headset in its jack. Anything else is off. The jack is not detected: choose the one you use. |
| `LARP_DS4_BT_VOLUME` | 0 to 100. Without it 80 for the speaker, 40 for a headset. **Start a headset at 20.** |
| `LARP_DS_POLICE_RADIO` | `0` keeps the police radio on the main output. |

The controller itself must be on in Tequila's settings, and Haptics not off (`LARP_DS_HAPTICS=0`). The speaker's gain
in decibels is the DualSense's (`LARP_DS_SPEAKER_GAIN_DB`). A change counts from the next start of the game.

The log then says `playing the controller's sounds on the Bluetooth DualShock 4`.

## Turn it off

Remove `LARP_DS4_BT_AUDIO` and start the game again. The controller is then sent exactly what it was before. If it
stays silent, noisy or odd after a crash, hold the PS button for 10 seconds to switch it off and on again.

## Where it does not apply

Over USB and through Sony's USB adapter the controller is a sound card of Windows'. A connected DualSense always goes
first. If the controller does not take the sound (three tries for each connection), it stays on the main output. The
microphone is not used.

## The 30 minutes

Once for each controller you have, `speaker` first, then five minutes of `headset`. Note the model (v1 or v2), the
Bluetooth adapter, and the time of anything odd.

1. **0-3 min, without the variable:** rumble, light bar and all buttons work, as a comparison.
2. **3-8, `speaker`:** a phone call and menu sounds come from the controller, clean, at the right pitch, and not from
   the main output as well. Is 80 too loud or too quiet?
3. **8-13, driving and shooting:** rumble starts and stops on time while a sound plays, the light bar follows the
   police lights, no press or stick movement is late or stuck. The sound does not stop when rumble starts.
4. **13-18, silence:** no hiss, buzz or clicks for five minutes with no controller sounds, then a phone call: does its
   beginning come through whole?
5. **18-21, reconnect:** during a sound, switch the controller off (hold PS for 10 seconds). The sounds go to the main
   output. Switch it on: within about 5 seconds they are back on the controller.
6. **21-23, change of link:** plug in the USB cable, then pull it. No stuck rumble, no lasting silence.
7. **23-28, `headset`** (start the game again): sound on both sides, nothing from the speaker, a volume that suits.
   Then unplug the headset: nothing should break.
8. **28-30, leave the game during a sound:** rumble and sound end, the light goes back, and the controller works in
   Windows (`joy.cpl`) without being connected again.

Please send `tequila.log` from the start of the game, and say how far you were from the adapter if the sound broke up.
