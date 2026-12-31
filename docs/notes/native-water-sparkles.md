# Native: water sparkles on AMD (open)

Status on 2026-12-29: there is a workaround, off by default as zadyma asked. The cause is not known.

## What is seen

Reflections on water flash and sparkle on an RX 6800 (RDNA 2). Reported by zadyma, on Native. They are gone with async compute off.
No other card has been tested.

## What is there now

- Settings > Advanced > **Water sparkle workaround** (`water_sparkles`, `waterSparkles` in the launcher), from PR #32. Off by default since
  `5fba4003`. It starts Native and its shader preparation with `LARP_ASYNC_COMPUTE=0`. That can cost frames.
- While it is off and the card is AMD's (vendor `0x1002`), the launcher says so in Settings > Graphics and in PC Setup, with a button that turns it
  on. Nothing turns it on by itself: the sparkles cannot be told from the program.
- `LARP_ASYNC_COMPUTE=0` changes two things at once:
  - the queues for the engine's compute work become graphics queues (`render/submit.rs`, `dispatch_type`);
  - the engine's own `async_compute_enabled` is held at 0 (`settings/held.rs`, `async_compute`).

## To check

1. Which of the two helps: `async_compute_enabled = off` in settings.ini alone, without the workaround, against `LARP_ASYNC_COMPUTE=0`.
2. Whether it is a matter of order. As it goes away without async compute, a missing wait or barrier between the compute and the graphics queue
   is a fair guess, but only a guess. Look at what the water and its reflections read that a compute queue writes.
3. Whether RX 7000 and RX 9000 have it too, and what the workaround costs in frames.
4. Whether the large star-shaped flares over water at sunset (also zadyma's, RDNA 2 with FSR 3.1.5) have the same cause.

With the cause fixed, the setting can go.
