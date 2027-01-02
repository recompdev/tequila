import assert from 'node:assert/strict'
import fs from 'node:fs'
import { test } from 'node:test'
import ts from 'typescript'

test('no page prints its own code', () => {
  // A lost `${row(` left the call's arguments on the Play page as text (2.0.0-rc1).
  const source = ts.createSourceFile('main.ts', fs.readFileSync(new URL('../src/main.ts', import.meta.url), 'utf8'), ts.ScriptTarget.Latest, true)
  const found = []
  const visit = node => {
    if (ts.isTemplateLiteralToken(node) && /^\s*(?:'[^'\n]*',|\)\}|\]\) \+ .*)\s*$/m.test(node.text)) {
      found.push(source.getLineAndCharacterOfPosition(node.getStart()).line + 1)
    }
    ts.forEachChild(node, visit)
  }
  visit(source)
  assert.deepEqual(found, [])
})
