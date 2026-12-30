// Correlate Native's two clock domains without equating their absolute origins.
// Example: node audit-native-feed.cjs <logs/run-id> 9 16 2781 3718
// stdout: one CSV row per complete interval. stderr: aggregates, times in us.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const [, , dir, lo, hi, first, last] = process.argv;
const out = console.error;
if (!dir || ![lo, hi].every(t => Number.isSafeInteger(+t)) || !(+lo >= 1 && +hi >= +lo) ||
    (first !== undefined || last !== undefined) &&
      (![first, last].every(t => Number.isSafeInteger(+t)) || +last < +first)) {
  throw Error('Expected timeline directory, start/end timeline numbers, optional first/last tick');
}
const read = f => fs.readFileSync(f, 'utf8').trim().split(/\r?\n/);
const avg = a => a.reduce((x, y) => x + y, 0) / a.length;
const med = (a, q = 0.5) => [...a].sort((x, y) => x-y)[Math.ceil(a.length * q) - 1];
const round = x => Math.round(x * 100) / 100;
const ticks = new Map();
for (const line of read(dir + '.txt')) {
  const [id, began, done, slack, dry, , built, taken] = line.trim().split(/\s+/).map(Number);
  if (![id, began, done, slack, dry, built, taken].every(Number.isFinite) || ticks.has(id)) throw Error('Incomplete or ambiguous tick file');
  ticks.set(id, {id, began, done, slack, dry, built, taken});
}
function align(rows) {
  // For each consecutive run of tick completions, fit one offset per file.
  // Align on ROWS only, independently of the size and position of any stall.
  const fits = [];
  for (const id of ticks.keys()) {
    const seq = rows.map((_, i) => ticks.get(id + i));
    if (seq.some(x => !x || !x.done)) continue;
    const offsets = seq.map((v, i) => v.done - rows[i].end);
    const shift = med(offsets);
    const error = avg(offsets.map(t => Math.abs(t - shift)));
    fits.push({seq, shift, error});
  }
  fits.sort((a, b) => a.error - b.error);
  return fits;
}
function busy(others, start, end) {
  // Sum the union, even if several compute queues run together.
  let stop = start, covered = 0;
  for (const o of others) {
    if (o.start >= end) break;
    covered += Math.max(0, Math.min(end, o.end) - Math.max(stop, o.start));
    stop = Math.max(stop, o.end);
  }
  return covered;
}
// CPU timestamps share tickhold's origin. They need no fitted GPU offset.
// The first mark is the recorder's final timestamp, just before D3D Close.
function publication(v, taken) {
  const parsed = v.line.match(/ cpu_us=([\d,]+) behind=(\d+) split=(\d) word=(\d) mapping=(\d) prefix=(\d)/);
  if (!parsed) return null;
  const us = parsed[1].split(',').map(Number);
  // Internal, late or discarded/replaced lists need not visit every stage.
  if (us.length !== 8 || us.some((x,i)=>!(x>0) || (i>0 && x<us[i-1]))) return null;
  const [closed,posted,got,acquired,grouped,flush,mapped,executed] = us;
  return {
    closing_from_take: closed-taken, close_to_post:posted-closed, pending:got-posted,
    anticipate_lock:acquired-got, processing:grouped-acquired, buffered:flush-grouped,
    mapper:mapped-flush, execute:executed-mapped, sent_from_take:executed-taken,
    word:+parsed[4], mapping:+parsed[5], prefix:+parsed[6]
  };
}
const data = [];
let missing = 0, large = 0, selectedLarge = 0;
for (let file = +lo; file <= +hi; file++) {
  const all = read(path.join(dir, 'timeline-' + file + '.txt')).map((line, i) => {
    const [queue, start, end] = line.trim().split(/\s+/, 3).map(Number);
    if (![queue, start, end].every(Number.isFinite) || end < start) throw Error('Invalid timeline ' + file + ' line ' + (i + 1));
    return {queue, start, end, line, index: i + 1};
  });
  const g = all.filter(t => t.queue === 0);
  const c = all.filter(t => t.queue >= 1 && t.queue <= 4).sort((a,b) => a.start-b.start);
  const rows = g.filter(t => t.line.includes("rows for the title's processor"));
  if (rows.length < 6) { out(file, 'too few row markers'); continue; }
  const [fit, alt] = align(rows);
  if (!alt || fit.error > 100 || fit.error * 3 >= alt.error) { out(file, 'ambiguous alignment'); continue; }
  out(file, 'first/last full ticks', fit.seq[1].id, fit.seq.at(-1).id, 'mean absolute residual / next best', round(fit.error), round(alt.error));
  for (let i=1; i<rows.length; ++i) {
    const frame = g.slice(g.indexOf(rows[i-1])+1, g.indexOf(rows[i])+1);
    const t = fit.seq[i], prev = fit.seq[i-1];
    // Count all long intra-frame gaps, excluding the previous frame's ROWS-to-present tail.
    for (let j=1; j<frame.length; j++) {
      if (frame[j].start - frame[j-1].end < 1000) continue;
      large++;
      if (t.id >= +first && t.id <= +last) selectedLarge++;
    }
    const starts = frame.filter((v, j) => v.line.includes('cs=3a79195f06d3ed85') &&
      frame[j+1]?.line.includes('back to the layouts between lists') &&
      frame[j+2]?.line.includes('cs=19e215b47ff9112a'));
    if (starts.length !== 1) { missing++; continue; }
    const a=starts[0], b=frame[frame.indexOf(a)+1];
    const gap = b.start - a.end;
    const overlap = gap > 0 ? busy(c, a.end, b.start) : 0;
    const rr = frame.filter(v=>/lists of our own|ray reconstruction evaluation/i.test(v.line) && v.end - v.start >= 1800);
    const pub = publication(b,t.taken);
    data.push({file, tick:t.id, line:a.index, gap, compute:overlap, uncovered:Math.max(0, gap-overlap),
      dry:t.dry, worst:Math.max(-t.slack,0), lead:prev.done-t.taken,
      simulation:t.built-t.began, handoff:t.taken-t.built,
      prior_end:a.end+fit.shift-t.taken, next_start:b.start+fit.shift-t.taken,
      rows_to_first:frame[0].start-rows[i-1].end, long_own:rr.length===1 ? rr[0].end-rr[0].start : NaN, pub});
  }
}
if (!data.length) throw Error('No matches');
const cpu = data.find(t=>t.pub)?.pub;
const fields = Object.keys(data[0]).filter(k=>k!=='pub').concat(Object.keys(cpu || {}));
console.log(fields.map(k => ['file','tick','line','word','mapping','prefix'].includes(k)?k:k+'_us').join(','));
for (const v of data) console.log(fields.map(k=>round(v[k] ?? v.pub?.[k] ?? NaN)).join(','));
const big=data.filter(x => x.gap>=1000);
out('Matched, missing, long intra-frame gaps, long at marker', data.length, missing, large, big.length);
out('Long marker gaps within 100 us of worst late submission', big.filter(t=>Math.abs(t.gap-t.worst)<100).length);
if (big.length) out('Median absolute error, long gaps', round(med(big.map(t=>Math.abs(t.gap-t.worst)))));
out('Uncovered mean / mean excluding marker gaps above 3000 us', ...[data, data.filter(x=>x.gap<=3000)].map(a=>round(avg(a.map(t=>t.uncovered)))));
for(const a of [big, data.filter(x=>x.gap<1000)]) {
  if (!a.length) continue;
  out('Count, medians (lead, simulation, handoff, prior_end, next_start)', a.length,
    ...['lead','simulation','handoff','prior_end','next_start'].map(k=>round(med(a.map(t=>t[k])))));
  const recorded=a.filter(t=>t.pub);
  if (recorded.length) out('CPU complete',recorded.length,...Object.keys(cpu).map(k=>{
    const vals=recorded.map(t=>t.pub[k]);
    return k+'='+(['word','mapping','prefix'].includes(k)?vals.reduce((s,n)=>s+n,0):med(vals));
  }));
}
if (first && last) {
  const part = [...ticks.values()].filter(t=>t.id>=+first && t.id<=+last);
  if (part.length!==last-first+1 || part.some(t=>!t.taken || !ticks.has(t.id-1))) throw Error('Noncontiguous tick interval');
  const selected = data.filter(t=>t.tick>=+first && t.tick<=+last);
  const late = selected.filter(t=>t.gap>=1000);
  if (selected.length) out('Selected GPU sample N, long intra-frame, long at marker, within 100 us, mean uncovered',
    selected.length, selectedLarge, late.length, late.filter(t=>Math.abs(t.gap-t.worst)<100).length, round(avg(selected.map(t=>t.uncovered))));
  out('All selected ticks, mean dry',part.length,round(avg(part.map(t=>t.dry))));
  // Sensitivity check. Keep typical previous frame, simulation and handoff times.
  const typical = part.filter(t=>{
    const prev = ticks.get(t.id-1).done - ticks.get(t.id-2)?.done;
    return prev>18000 && prev<24000 && t.built-t.began>7500 && t.built-t.began<=9500 &&
      t.taken-t.built>=600 && t.taken-t.built<=1600;
  });
  for (const group of [part,typical]) {
    out(group===part ? 'All' : 'Typical', group.length);
    for (const [low,high] of [[-Infinity,1000],[1000,2000],[2000,3000],[3000,5000],[5000,Infinity]]) {
      const a=group.filter(t=>{const lead=ticks.get(t.id-1).done-t.taken;return lead>=low&&lead<high});
      if (!a.length) continue;
      out('lead',low,high,'N, dry>=1ms, mean dry, median tick-to-done',a.length,a.filter(t=>t.dry>=1000).length,
        round(avg(a.map(t=>t.dry))),med(a.map(t=>t.done-t.began)));
    }
  }
  for(const delta of [500,1000,1500,2000]) {
    out('Fixed-deadline model (advance, mean reduced worst gap)',delta,round(avg(part.map(t=>Math.min(delta,Math.max(0,-t.slack))))));
  }
}
