import assert from 'node:assert/strict'
import test from 'node:test'
import { logLevel } from '../src/log-level.js'

const at = '2026-12-31T17:17:48.081665Z'

test('The written level counts, whatever the line says and wherever it goes', () => {
  for (const source of ['stderr', 'stdout']) {
    assert.equal(logLevel(source, `${at}  INFO larp_gpu::host: 0 errors, error_count=0, panicked=false`), 'info')
    assert.equal(logLevel(source, `${at} DEBUG x: Error: no`), 'info')
    assert.equal(logLevel(source, `${at}  WARN larp_gpu::streamline: DLSS INT8 skipped`), 'warn')
    assert.equal(logLevel(source, `${at} ERROR tequila: device removed`), 'error')
  }
})

test('What a program says as it ends is an error', () => {
  for (const line of [
    'Error: NVIDIA RTX PRO 5000 (LUID 00000000000124a0) runs without Resizable BAR',
    'error[E1]: x',
    'fatal runtime error: stack overflow',
    "thread 'main' panicked at src/main.rs:1:1:",
    "thread 'larp-window' (1234) panicked at src/host.rs:9:9:",
    'unhandled exception 0xe06d7363 at KERNELBASE.dll+0xc569a',
  ]) assert.equal(logLevel('stderr', line), 'error', line)
})

test('Ordinary lines are not marked', () => {
  for (const line of [
    '', '   ', 'engine         native', 'programs 12 errors 0', 'C:\\error\\panicked at\\tequila.exe', 'errors: none',
    'PROGRESS 3/9', 'an error: inside a sentence', 'WARN without a time',
  ]) assert.equal(logLevel('stdout', line), null, line)
  assert.equal(logLevel('stdout', undefined), null)
})

test('The launcher’s last word is marked only when the run went wrong', () => {
  for (const line of [
    'Crash (0xC0000005 access violation): check crashes.log', 'Ended 2026-12-29T08:57:26Z with 0x00000001',
    'Ended 2026-12-29T08:57:26Z with 0x00000065', 'Play ended with exit code 1 (0x00000001).', 'Play ended with exit code -1 (0xffffffff)', 'Play ended unexpectedly',
    'The native version cannot start: no pack',
  ]) assert.equal(logLevel('launcher', line), 'error', line)
  for (const line of [
    'Ended 2026-12-29T08:57:26Z with 0x00000000', 'Game stopped', 'Play • C:\\Error\\tequila.exe', 'exit code 0', 'LUID 0x000124a0',
  ]) assert.equal(logLevel('launcher', line), null, line)
})

test('A line of a megabyte does not hold up the console', () => {
  const start = performance.now()
  for (const line of [`thread '${"'".repeat(1 << 20)}`, 'x'.repeat(1 << 20), ' '.repeat(1 << 20)]) logLevel('stderr', line)
  assert.ok(performance.now() - start < 1000)
})
