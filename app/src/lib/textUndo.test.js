import test from 'node:test'
import assert from 'node:assert/strict'
import { isTextField } from './textUndo.js'

test('isTextField accepts fields you type in', () => {
  for (const type of ['text', 'password', 'number', 'search']) {
    assert.equal(isTextField({ tagName: 'INPUT', type }), true, type)
  }
  assert.equal(isTextField({ tagName: 'TEXTAREA' }), true)
  assert.equal(isTextField({ tagName: 'DIV', isContentEditable: true }), true)
})

test('isTextField rejects everything else', () => {
  for (const type of ['range', 'checkbox', 'color']) {
    assert.equal(isTextField({ tagName: 'INPUT', type }), false, type)
  }
  assert.equal(isTextField({ tagName: 'SELECT' }), false)
  assert.equal(isTextField({ tagName: 'BODY' }), false)
  assert.equal(isTextField(null), false)
})
