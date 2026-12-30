'use strict';
// One NVIDIA sampler for the lifecycle of the local launcher. Driver samples
// include other processes. The Native log supplies the real present rate.
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const id = process.argv[2];
const probe = id === '--probe';
if (!probe && !/^\d+-\d+$/.test(id)) throw Error('Expected the run ID from queues.cmd');
const tool = path.join(process.env.SystemRoot, 'System32', 'nvidia-smi.exe');
const args = ['--query-gpu=timestamp,index,name,utilization.gpu,utilization.memory,clocks.current.graphics,power.draw,temperature.gpu,memory.used',
  '--format=csv,nounits'];
if (!probe) args.push('--loop-ms=500');
const out = probe ? process.stdout : fs.createWriteStream(path.join(__dirname, 'logs', id + '-gpu.csv'), {flags:'a'});
const sampler = spawn(tool, args, {windowsHide:true, stdio:['ignore','pipe','inherit']});
const stop = () => {
  if (sampler.pid && sampler.exitCode === null && !sampler.killed) sampler.kill();
};
sampler.on('error', e => console.warn('GPU sampler unavailable:', e.message));
out.on('error', e => { console.warn(e.message); stop(); });
sampler.stdout.pipe(out, {end:!probe});
if (!probe) {
  const launcher = spawn(path.join(__dirname, 'tequila-launcher.exe'), [], {cwd:__dirname, stdio:'inherit'});
  launcher.on('error', e => { console.error(e.message); process.exitCode = 1; stop(); });
  launcher.on('exit', code => { process.exitCode = code ?? 1; stop(); });
  process.on('exit', stop);
  for (const sig of ['SIGINT','SIGTERM','SIGHUP','SIGBREAK']) process.on(sig, stop);
}
