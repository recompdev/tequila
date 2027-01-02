# Gyro controls

This ports [Larp More Better's controller gyro](https://github.com/larp-more-better/larp-more-better/pull/389) to Tequila. It adds motion to the game's camera instead of emulating the right stick. Your existing stick, mouse, vibration, and adaptive-trigger settings still control those features.

Open **Controls → Gyro aiming** in the launcher or the in-game F10 Controls page. Gyro is **Off** on a fresh installation. Pick:

- **Always** to steer during normal camera control (including driving).
- **Only while aiming** to steer when the game enters its aiming camera. Holding the brake is not aiming.
- **Only while on foot** to steer while your character is on foot; driver and passenger seats are excluded.

Menus, map, focus loss, and a locked or cinematic camera don't apply motion. With gyro enabled you can choose Player, World, Local yaw, Local roll, Local yaw + roll, or Laser pointer. Horizontal and vertical sensitivity start at 2.0 and move in 0.1 steps. Touchpad pause is on by default: rest a finger on the pad to reposition the controller without turning. For drift, use the in-game **Recalibrate gyro** control with the controller still.

The included math is derived from Longshot PR #699 via Larp More Better; the original GPL notices are kept in the source.
