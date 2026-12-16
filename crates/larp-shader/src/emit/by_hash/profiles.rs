// The entries of `by_hash::PROFILES`: per-shader optimization profiles (`OptProfile`),
// keyed by the program's 16-hex BLAKE3 hash. This file is not in `crate::sources()`: each
// program's cache key takes what applies to it (`crate::emit::rules_for`).
//
// Adapted from @frizzynero (nerofrizzy/Whiskey v0.1.1). Every entry selects only
// semantics-preserving IR CSE/LICM/descriptor/sinking/rematerialization/wide-load
// scope without altering floating-point math or Radeon branch workarounds.
//
// Entries marked "open-world 4080" are the live RTX 4080 open-world auto-tune winners
// (tequila-perf 8bac973), each re-measured against the prior entry or the Auto default.
&[
    // --- Compute Shader Profiles ---
    (0x922e1d0ee1e19a85, OptProfile::BalancedRemat),     // open-world 4080: -0.012 ms vs NoHoist
    (0x776d835da5ffa646, OptProfile::NoHoist),           // open-world 4080: 0.612 -> 0.574 ms (-6.1%)
    (0x5cf00dc39042edaf, OptProfile::BalancedRemat),
    (0xbe6ce5d849d51127, OptProfile::BalancedSinkRemat),
    (0x6bb493a39685ddcc, OptProfile::AggressiveRemat),
    (0x919bafe017d59512, OptProfile::NoHoistWide),
    (0xf133e35efed2a48a, OptProfile::AggressiveSinkRemat),
    (0xdf11dcd012cd7382, OptProfile::AggressiveRemat),   // open-world 4080: 0.575 -> 0.559 ms (-2.7%)
    (0x0a5ecfee6b79e13b, OptProfile::AggressiveRemat),   // open-world 4080: 0.186 -> 0.165 ms (-11.3%)
    (0xa3d1a26ad0c8c2cd, OptProfile::NoFixed),
    (0x1c8165626a581de4, OptProfile::NoHoist),
    (0x20b78ee12ecdb57d, OptProfile::BalancedSinkRemat),
    (0xcf7a9d328289d2a8, OptProfile::LoopOnlyDescWide),
    (0x348e1e8c414c7eca, OptProfile::NoFixed),
    (0x9938c251a313fe28, OptProfile::LoopOnlyDescWide),
    (0xab5455fc6abb804f, OptProfile::NoFixed),
    (0x9c15f00bc28065f6, OptProfile::AggressiveSinkRematWide),
    (0x5a51983c7d66607b, OptProfile::WideLoads),
    (0xd6dba265fd10bc2b, OptProfile::AggressiveSinkRematWide),
    (0x7a071f906f98311b, OptProfile::WideLoads),
    (0x407e2119439e40e1, OptProfile::WideLoads),
    (0x9be0368502fe75a0, OptProfile::WideLoads),
    (0xb6df66af105d8b2d, OptProfile::LoopOnlyDescWide),
    (0xbba90b2f0ff2eada, OptProfile::LoopOnlyDescWide),
    (0x5b6eed17c131f881, OptProfile::NoHoistWide),
    (0x231d2daa66789312, OptProfile::LoopOnlyDescWide),
    (0xd9978c76c746d809, OptProfile::WideLoads),
    (0x9a6eb0b35e956927, OptProfile::LoopOnlyDescWide),

    // --- Pixel & Paired Mesh Shader Profiles ---
    (0x48e74d16cbfa45e3, OptProfile::BalancedRemat),     // open-world 4080: -0.010 ms vs BalancedRematWide
    (0x6539386abadf88c7, OptProfile::Standard),          // open-world 4080: 0.350 -> 0.321 ms (-8.1%)
    (0xd141233c6ef29641, OptProfile::AggressiveRemat),   // open-world 4080: 0.249 -> 0.237 ms (-4.8%)
    (0x144249440a4b420e, OptProfile::Balanced),          // open-world 4080: 0.130 -> 0.119 ms (-8.5%)
    (0xa944b2f732760372, OptProfile::BalancedRematWide),
    (0xe5a6ec7657990b89, OptProfile::NoHoistWide),
    (0x21e71a8255a23fba, OptProfile::NoHoist),
    (0x94d281151ca58b4f, OptProfile::LoopOnlyDescWide),
    (0xef5409053e14aa82, OptProfile::LoopOnlyDescWide),
    (0x6695d7f5e3f6d351, OptProfile::WideLoads),
    (0x818a9a0ec6a53abb, OptProfile::AggressiveSinkRemat),
    (0x093c64546c55554e, OptProfile::AggressiveSinkRemat),
    (0x78a7a69c077ecfdc, OptProfile::BalancedSinkRemat),
    (0xb36c288fccc767b0, OptProfile::BalancedSinkRemat),
    (0x3488a0567a9d10df, OptProfile::WideLoads),
    (0x8fc72d8fa74c12f0, OptProfile::WideLoads),
    (0xa0f0a3c97bd2074d, OptProfile::NoHoistWide),
    (0x4ee6e34d8e008c63, OptProfile::NoHoistWide),
    (0x398971d1222d8f95, OptProfile::Balanced),          // open-world 4080: 0.235 -> 0.159 ms (-32.5%)
    (0x1cd9bc634417a981, OptProfile::BalancedRemat),
    (0x3711fdad456538a1, OptProfile::RematOnly),
    (0xea2eadde55090b27, OptProfile::RematOnly),

    // --- Explicit Standard Pins (prevent Auto Balanced heuristic from hurting hot-loop shaders) ---
    (0xbad01f53f53248e5, OptProfile::Standard),
    (0x117143a278e9a631, OptProfile::Standard),
    (0x6318f669e4f17d65, OptProfile::Standard),
    (0x1af4a50c7fb40c97, OptProfile::Standard),
    (0x8cb27ccf2d50c606, OptProfile::NoHoist),           // open-world 4080: 0.263 -> 0.254 ms
    (0x982f3cccd5c04294, OptProfile::Standard),
    (0x488b12f581b37bfc, OptProfile::NoHoist),           // open-world 4080: 0.190 -> 0.173 ms (-8.9%)
]
