# The Fast-Stream Cache's two codecs (Native)

`LARP_PC_FAST_CACHE_CODEC=lz4|gdeflate`, `lz4` by default. Only with the cache on (`LARP_PC_GDEFLATE_CACHE=1`).

| | `gdeflate` | `lz4` |
|---|---|---|
| Read from the drive | DirectStorage | DirectStorage |
| Unpacked by | the card (driver or shader, on a compute queue) | 2 to 4 threads of the processor (`LARP_PC_FAST_CACHE_THREADS`) |
| To the texture | DirectStorage's copy queue | the same |
| `layout_version` in the store's keys | 1 | 2 |

Both may lie in one store; neither finds the other's levels. After a change of codec the cache fills anew, and with a cap the other's levels go as
they age. Without a cap (`full`) they stay, and take their room.

## Why DirectStorage's own queue for custom formats

LZ4 levels are requests with `DSTORAGE_CUSTOM_COMPRESSION_0`. DirectStorage reads, `fast_unpack.rs` unpacks into DirectStorage's upload memory, and
DirectStorage copies. One batch, one status and one fence value are as before, so the files' queue waits for the same fence and no thread waits for a
read. The other way (`DESTINATION_MEMORY` with format `NONE`, then an upload of our own) needs a second submission after the processor is done, a
fence signalled by hand, and upload memory of our own, for the same reads and the same copy. It was weighed on paper and not built.

Upload memory is write-combined: LZ4 reads back what it wrote, which is very slow there. Each piece (256 KiB) is unpacked into a thread's own memory
and then written once from beginning to end.

## Measured

RTX 4080, 24 threads, DirectStorage 1.4, the game's own textures: an even sample of the 138 GiB of plain ones in `data/ttdb`. Other programs were
compiling at the same time, so speeds are low and only compare within a table.

Size and speed (288 MiB, `fast_codec_bench.rs`; 4 KiB pages as the store has them, unpacking by the processor with one thread):

| | of the raw size | in pages | packs, 1 thread | packs, 16 | unpacks |
|---|---|---|---|---|---|
| GDeflate, as in play | 47.4 % | 51.5 % | 22 MB/s | 171 MB/s | 75 MB/s |
| LZ4, as in play | 55.6 % | 59.9 % | 95 MB/s | 714 MB/s | 715 MB/s |
| LZ4, 16 looks (`level` 0 and up) | 50.4 % | 54.6 % | 17 MB/s | 142 MB/s | 571 MB/s |

So LZ4 takes 16 to 17 % more room and packs about 4 times as fast. With 16 looks it is 6 % more, and no faster to pack than GDeflate.

What a fixed 8.5 ms compute workload takes longer while textures come (`fast_unpack_tests.rs`, medians, two runs each):

| | 1000 MB/s | 2000 MB/s | frames a tenth longer than usual, all four runs |
|---|---|---|---|
| nothing | | | 0 of 947 |
| GDeflate | +0.11, +0.13 ms | +0.17, +0.10 ms | 29 of 1958 |
| LZ4 | +0.01, +0.01 ms | +0.03, +0.01 ms | 2 of 1761 |

With nothing beside it GDeflate brought 2.2 to 4.0 GB/s, LZ4 1.0 to 2.4. Counted at the queues: GDeflate sends lists to a compute queue, LZ4 to copy
queues only.

## Which one

- LZ4 where the card is the limit (4K, ray tracing, path tracing), and where the cache is filled during play.
- GDeflate where the processor is: 1000 MB/s of texels took LZ4 about 1.1 to 1.4 threads' time on that busy machine. Also where room on the drive is
  short, or where as much as possible has to come at once.

Live RTX 4080 + i9-12900K `city_60s.flight` A/B runs confirmed `lz4` outperforms `gdeflate` in both 1080p warm cache hits (`+1.4%` avg / `+11.9%` 0.1% low) and 1440p VIPT Path Tracing (`+2.3%` avg / `+21.2%` 1% low) while packing ~4x faster, so `lz4` is the default (`LARP_PC_FAST_CACHE_CODEC=gdeflate` restores GPU decompression).

## Open

Three long test runs, in which GDeflate and LZ4 loaders and several devices were made one after the other, ended in an access violation. The one caught
in a debugger was on a thread of NVIDIA's driver (`nvwgf2umx.dll`, 621.14), reading memory that was freed. 191 further runs of the same sequence
(103 with GDeflate alone, 51 with LZ4 alone, 37 with both) had none, so neither the cause nor the codec is known. The game makes one loader and one
device and never lets go of either, but a crash in that library with the cache on should be looked at with this in mind.
