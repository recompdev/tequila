// Where the title's buffers begin in their views. Most builds keep that below 16 bytes, and hand it over two bits
// for each buffer in a word of the pass. One that finds views by number (numbers.rs) may lay many small buffers in
// one large view: it is handed over whole there (-DNUMBERS), by the same numbers, two bits being one buffer.
#ifdef NUMBERS
cbuffer UserData : register(b0, space0) { uint4 ud[4]; uint4 starts[4]; };
uint startOf(uint i) { return starts[i >> 2][i & 3u]; }
// The same of what stands in the lists, behind them: all bits set where the build's own table has it.
#define BEGINS(place, slot) (lists.Load((place) + 1024u) != 0xffffffffu ? lists.Load((place) + 1024u) : shifts.Load(min(slot, 2097151u) << 2u))
#endif
