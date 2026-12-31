import assert from 'node:assert/strict'
import test from 'node:test'
import { settingsExportName } from '../src/settings-export.js'

test('an export is named by the local date and time', () => {
  // (Built from local parts: the same in every time zone.)
  assert.equal(settingsExportName(new Date(2026, 11, 31, 23, 5, 9)), 'tequila-settings-2026-12-31_23-05-09.json')
  assert.equal(settingsExportName(new Date(2027, 0, 1, 0, 0, 0)), 'tequila-settings-2027-01-01_00-00-00.json')
})

test('a name has nothing Windows refuses, and names sort by time', () => {
  const names = [new Date(2026, 8, 9, 9, 9, 9), new Date(2026, 8, 9, 10, 0, 0), new Date(2026, 9, 1, 0, 0, 0)].map(settingsExportName)
  for (const name of names) assert.match(name, /^tequila-settings-\d{4}-\d{2}-\d{2}_\d{2}-\d{2}-\d{2}\.json$/)
  assert.deepEqual([...names].sort(), names)
})
