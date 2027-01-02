# Reading test results

What to do when a test fails that your change has nothing to do with. Measured on v1.1.0 (`156812b6`) on 31 December 2026 and 1 January 2027: Windows 11 in Portuguese, RTX 4070 Ti, `dxc` 1.9.2602.17 in the folder of Windows SDK 10.0.26100.0, debug builds. Another card, driver or language can give other results: compare with an unchanged `main` on the same PC before you blame a change, and correct this page when it no longer fits.

## In short

1. Run the suites one after another, with nothing else on the graphics card.
2. Run each test that failed again, alone. One that passes alone depends on what ran beside it; look for it below.
3. A test that fails alone too: run it on an unchanged `main`. If it fails there, it is not yours.
4. Report both: what failed in the whole run, and what failed alone.

```powershell
# One test alone (in native\ for Native's crates). The name is the whole path that the failure shows.
cargo test --locked -p tequila-pc --lib -- --exact render::space::tests::a_name --test-threads=1
```

For `tequila-pc`, [PC_SYSTEM.md](../native/docs/PC_SYSTEM.md) gives the way to run everything: `--release` and `--test-threads=1`. In a debug build with one thread for each processor, 10 to 20 tests failed in every whole run here, and 1 to 4 now (see "the device is gone" and "Others").

## Counting

- **Take the last `test result` line of a test program.** Some tests start the program again for themselves, and its line `1 passed` is in the log too. The launcher's backend has two of those: adding up all lines gives two tests too many.
- **A program that ends early has no result line.** With `exit code: 0xc0000005, STATUS_ACCESS_VIOLATION` the tests that had not run yet are missing, and are not passed. Compare with the list: `<test program> --list`.
- A test that has to panic ends in `- should panic ... ok`. A search for `<name> ... ok` misses it.
- **`ok` can mean that nothing was tested.** Many tests of `render::` return at once when there is no Direct3D 12 device, and there is none after the shared one is gone. Search the log for `0x887A` before you count what passed.
- `--no-fail-fast` lets the other programs run after one has failed.
- Root, `native/` and `launcher/src-tauri/` are three workspaces. `cargo test` in one tests nothing of the others.

## Fail alone too

| Test | Where | Cause | What to do |
| --- | --- | --- | --- |
| `pipeline_keys`, `translation_inputs`, `replacement_inputs` | `crates/larp-gpu/tests/v072_cache_compat.rs` | They compare sources with digests of an earlier version, and the sources have changed since | Known. Whoever makes a release decides on new digests. Do not change them to make the test pass |
| `shipped_replacements` | The same file | `target/shader-replace` is missing. Building `larp` makes it | Build `larp` first, or leave it out: `-- --skip shipped_replacements`. Not tried here after a build |

These failed on v1.1.0 as well, and are corrected together with this page:

| Test | Cause |
| --- | --- |
| `autosave_line_shows_local_time_and_elapsed_minutes` (`tequila-pc`) | It expected English, and the text is in the language of Windows. With `LARP_LANGUAGE=en` it passed |
| `a_card_of_6_gb_does_not_go_over_what_windows_gives_it_however_calm` (`tequila-pc`) | Since `b00bc90b` the margin depends on the card found. The test did not say that it is about one with 6 GB |
| `the_quad_masks_program_is_its_sources_signed_and_takes_the_position_alone` (`tequila-pc`) | It compared bytes. The tracked file is from `dxc` 1.8.2502.11, and the SDK's folder keeps its number when a newer one comes. The instructions are the same |
| `no_thread_stays_open_or_stopped` (`tequila-pc`; failed only beside others) | It counts the handles of the whole process, and other tests open hundreds meanwhile |
| Two in `launcher/tests/locales-v090.test.mjs` | With `core.autocrlf=true` Git wrote CRLF, and the test wants LF |

Files that Git wrote with CRLF before stay as they are after an update. Commit your changes, delete the files in `launcher/src/locales/tequila` and get them back with `git checkout -- launcher/src/locales/tequila`.

## Fail only beside others

### `tequila-pc`: the device is gone

Many tests of `render::` fail at once with `0x887A0005` (device removed), at a buffer, a fence or an allocator. It is one failure, not many: Direct3D 12 gives a process one device for each card, so when it goes, all tests that use it at that moment fail. Those that begin later get no device and pass without testing anything: in one run all 14 tests of `render::renewed::light`, some of which take many seconds, were `ok` within a hundredth of a second. `reno4_game_ui_white_is_independent_of_the_scene` insists on a device, so it fails in such runs (`D3D12 device for UI brightness test`).

`0x887A0005` only says that the device is gone. The reason (`GetDeviceRemovedReason`, in the message `the device is there: ...` of some of the tests) tells two cases apart:

**`0x887A0001`, invalid call: found and corrected.** `render::residency_priority::tests::what_is_no_memory_is_refused_without_a_call` gave a command queue to `SetResidencyPriority`. A queue is an `ID3D12Pageable` too, so the call was made, and the runtime did not only refuse it but removed the device. The test looked at the refusal alone and passed. `raise` now refuses what is neither a heap nor a resource before the call, and the test asks whether the device is still there. The game itself only gives it heaps and buffers.

- With the old code that test beside two of `render::renewed::light` lost the device in 5 of 5 runs, and those two without it in 0 of 3. With the new code: 0 of 3.
- Whole runs before: 5 of 6 lost the device there, with 14 to 16 failures; the sixth lost it earlier, in the other way. Whole runs after: 0 of 28 lost it there.
- A whole run takes about 100 seconds now, not 50: the tests of the light run to their end.

**`0x887A0006`, the card hung: corrected in the tests, and why the driver hangs is not known.** About five seconds into a whole run, now and then. Windows logs event 153 of `nvlddmkm` in the same second. It came when the only queue for dispatches (`D3D12_COMMAND_LIST_TYPE_COMPUTE`) of the process was made or let go while other tests gave the card work. The first test that does so is `render::cardawake::tests::a_count_ends_and_is_sent_again`, and it does nothing that Direct3D forbids: it waits for all its work first. Now the tests make one such queue with their first device and keep it until the process ends (`keep` in `d3d.rs`), as the game keeps its own. That test itself is as it was.

Whole runs that were ended after 5.6 to 6.5 seconds:

| Run | Device lost |
| --- | --- |
| Before | 14 of 106 |
| **With the kept queue** | **0 of 100** |
| Before, without `cardawake`, or with that test only sleeping | 0 of 81 |
| Before, that test lets nothing go that it made | 0 of 90 |
| Before, that test makes its objects, does not count, and lets only its queue go | 6 of 48 |
| Before, the same, but lets all go except its queue | 1 of 45, while it made them |

The 14 of 106 include 40 runs without `unlocks_with_sums_and_with_copies_never_leave_old_bytes_on_the_card` and 40 without `sanitize_copies_return_home_on_a_compute_list`. Both often were at work then, and have no part in it.

If it comes back, this is not the cause:

- The count's timestamps.
- An object, or the memory of a list, that goes while the card is still at work with it. A check of every release found none at that time, in 3 runs.
- A fence that goes while another queue still has to wait for it: more than 6,000 times on purpose, and the device stayed.
- The card being idle before (0 of 30), or all processors being busy (0 of 9), with the modules that run at that time alone.

It did not come outside a whole run, not even with 423 such queues made and let go one after the other beside other queues, mappings and allocations. `TEQUILA_D3D_DEBUG=1` needs the optional feature Graphics Tools of Windows (`d3d12SDKLayers.dll`). It was not installed on this PC, so the debug layer has not been tried.

### `tequila-pc`: the whole program stands still

16 to 32 tests of `render::` stood still at once (`has been running for over 60 seconds`), without a lost device. It has not come since the tests keep a queue for dispatches (see above):

| Whole runs, one with and one without in turn | Went through | Stood still | Access violation | One test waited for ever |
| --- | --- | --- | --- | --- |
| Without the kept queue | 5 | 2 | 1 | 0 |
| With it | 7 | 0 | 0 | 1 |

In 8 more runs without it, but without `cardawake` too, none stood still. The stacks of all threads show some of them in calls to the graphics kernel of Windows that do not return (giving a queue work, making and freeing queues and memory), and the others waiting for those. That both have the same cause is likely, not shown.

If it does come, end the program and run it again. A test or two with that message is no standstill: some of the light's take about a minute.

**One test alone that waits for ever** is something else. `engine::update_profile::tests::no_thread_stays_open_or_stopped` starts the program again for itself, and that process sometimes did not end. It does not use the card. The cause was in `Thread::stack` (`larp-loader`, `stacks.rs`), which stops a thread to read where it is, and asked Windows which function an address is in (`RtlLookupFunctionEntry`) while the thread stood still. A thread stopped while it loads a module holds the lock that this needs: each waited for the other. In all five hung processes whose stacks show it, the stopped thread was loading one. Now only the thread's stack is copied while it is stopped, and read when it runs again.

That process alone, twelve at a time, the old and the new program in turn: 4 of 1,200 did not end before, and 0 of 1,200 with the first version of the correction. In a later series none of 1,209 stood still with the final version, but none of 1,209 with the old program either: it is too rare for such a series to prove much, and the next test does. `stacks::tests::a_thread_that_loads_a_module_is_not_kept_from_it` (`larp-loader`) brings it about on purpose: the old code stood still in 3 of 3 runs, at the second or third module; the new one passed 120 of 120.

Two more ways to stand still or crash were found in the same place and corrected. The game looks at its threads in the same way (`LARP_UPDATE_PROFILE`, `LARP_PC_RENDER_LOOKS`, `LARP_PC_HITCH_CHAIN`, `LARP_STACKS`, and by itself when it stands still), so they concern it too; neither was seen there in these tests:

- Two threads that look at each other at once stopped each other for good, in 3 of 3 runs within 40 looks. Now one thread at a time is stopped (`two_that_look_at_each_other_both_go_on`).
- Windows 10 has no `RtlVirtualUnwind2`, and the older `RtlVirtualUnwind` reads wherever the registers point. With that one alone, 4 of 12 processes crashed within 8 seconds of looks without pause. Now what it will read is checked first (`nothing_beyond_the_stack_is_read_whatever_the_registers_say`, for both functions). This was tried on Windows 11 with the newer function left out, not on Windows 10.

`stacks::tests::the_process_knows_all_of_its_threads` fails at times when many test programs run at once (2 of 120, ten at a time): it wants 1,000 whole answers of 2,000. Two tests of `callhook` that share a counter (`ORDER`) can fail together. Both are as they were.

### `larp-gpu`: `rt::prebuilt_tests`

16 or 23 tests fail together. **Only the first one counts**: the others show `PoisonError`, since they wait for a lock that it held when it failed. The first was one of these three:

- `a_recording_holds_the_old_slab_through_stale_table_retirement`
- `an_old_reader_keeps_the_old_lease_until_it_is_dropped`
- `a_replayed_copy_list_lands_once`

Each of them saw memory still held that should have been let go. The group passed in 10 of 10 runs alone, and all of `rt::` in 8 of 8, so something outside `rt.rs` that runs meanwhile has a part in it. What it is, is not known. It happens on an unchanged `main` too.

### Access violations

The test programs of `larp-gpu` and `tequila-pc` sometimes end with `0xc0000005`, on an unchanged `main` too (`larp-gpu`, before v1.1.0: 3 of 10 runs). The cause is not known. Run the program again; see "Counting" for what was left out.

### Others

Of 22 whole runs of `tequila-pc` that went through with the device there, unless another number is given.

| Test | Seen |
| --- | --- |
| `cold_keep_hands_off_only_temporary_states_after_copying_their_blobs` | Fixed: it compared the bytes of two blobs of one state, of which NVIDIA's driver leaves four as the memory was, with a checksum over them. It now asks Direct3D whose a blob is. Before, on v1.1.0: 7 of 10 alone |
| `many_rows_at_once_lie_where_they_should_and_go_again` | A worker thread had not come far enough yet. 9 of 22 |
| `what_is_left_goes_on_beside_the_game` | All 24 pipelines were made before it could be told to stop. 8 of 22, and alone too: 14 of 108 |
| `exact_wake_with_dekker_fence_never_loses_a_wake_under_contention` (`engine::futex`) | `a sleeping worker missed queued work`. 2 of 22. Corrected: the test was at fault, see below |
| `a_contact_sheet_shows_what_is_in_the_textures` | The picture it wants to read is not there. 2 of 22, passed alone |
| `neither_a_late_list_nor_a_pending_mapping_can_age_out` | 2 of 22, passed alone |
| `they_go_in_only_over_the_code_...` (`tick_4dcd`), `rollback_restores_every_other_site_...` (`audio_cmd_ring`), `direct_lists_keep_queue_boundaries_...` (`streamed_geom_eh`) | No free page near the test's own image (`no free page near`, `NoRoom`). Each 1 of 22, passed alone |
| `a_thread_that_stands_still_keeps_its_number`, `nothing_stays_behind_when_the_program_ends`, `a_state_somebody_draws_with_does_not_go`, `structures_compaction_and_retired_scratch_...`, `a_list_says_how_long_the_card_took_...`, `the_titles_processor_finds_what_the_card_wrote`, `an_upscaler_mode_chosen_in_f10_...` | Each 1 of 22. Not looked into |
| `fast_startup_auto_claim_binds_free_pad_once_without_a_press` (`tequila-input`) | 2 of 6 |
| `the_longest_wait_for_the_card_counts` | Reads a value that is one for the whole process. 1 of 6 |

**`exact_wake_with_dekker_fence_never_loses_a_wake_under_contention`** called a wake lost when one worker had returned from `park_timeout` twice and older work was still there. No wake was lost:

- In all 6 failures that were measured, the work lay with other workers that were awake already (5 or 6 where the log shows it), and they took all of it. The worker in question was left asleep for the check, and nobody had to wake it.
- It had not waited its 200 ms either, but a few microseconds. `WaitOnAddress`, on which `park` is built, also returns when somebody wakes another address of the same 128 groups (address / 32) in the process. Measured with words that nobody changes: 15 of 15 sleepers in a group that was being woken returned early, and 0 of 273 in other groups. So it failed only beside other tests.
- For the game this is harmless: a worker that gets up for nothing looks for work and sleeps again. The wake does not go to the neighbour instead of its own sleeper (0 of 14 million).

The test now goes by what the workers say and not by time: a wake is lost when there is work and every worker sleeps after a last look that found none. Measured in debug builds, the starts of whole runs without `render::`, three at a time:

| | Failed | Workers woken in a run (median) |
| --- | --- | --- |
| Before | 13 of 300 | 512 to 800, and none at all in 43 runs |
| After | 0 of 300 | about 30,000 |

It also finds more. With `wake_exact` broken on purpose, in a copy of both outside the crate:

| Fault | Before | After |
| --- | --- | --- |
| Without the fence, optimized | 0 of 100 | 33 of 60 |
| Without the fence, debug | 0 of 100 | 4 of 60 |
| One wake too few | 0 of 20 | 24 of 24 |
| One `unpark` in 200 left out | 1 of 20 | 24 of 24 |

With the fence, 96 million single wakes at the moment workers go to sleep lost none.

## The launcher

- `npm run locales:template` writes hundreds of keys that the tracked `en.template.json` does not have. For a small change, add your own keys by hand, in sorted order.
- `launcher/src/locales/tequila/` has LF; most files in `launcher/src/locales/` have CRLF. Keep each as it is.
- A text that all languages have at the same place conflicts between two branches that both add one. Keep the lines of both.
