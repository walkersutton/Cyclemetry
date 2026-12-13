import { describe, it } from 'node:test'
import assert from 'node:assert/strict'
import { exportSeconds, footageSpan } from './exportSpan.js'

describe('exportSeconds', () => {
  it('is the window length at real time', () => {
    assert.equal(exportSeconds({ start: 60, end: 90 }, 3600), 30)
    assert.equal(exportSeconds({}, 3600), 3600)
  })
  it('is the target length for a time-lapse', () => {
    const scene = { start: 0, end: 1000, target_duration: 10 }
    assert.equal(exportSeconds(scene, 1000), 10)
    // Exports with footage ignore the time-lapse.
    assert.equal(exportSeconds(scene, 1000, true), 1000)
  })
  it('is zero for an empty window', () => {
    assert.equal(exportSeconds({ start: 90, end: 60 }, 3600), 0)
  })
})

describe('footageSpan', () => {
  it('cuts the window to the footage', () => {
    assert.deepEqual(footageSpan({ start: 0, end: 3600 }, 3600, 100, 60), {
      start: 100,
      end: 160,
    })
    assert.deepEqual(footageSpan({ start: 120, end: 140 }, 3600, 100, 60), {
      start: 120,
      end: 140,
    })
  })
  it('is null when the footage misses the window', () => {
    assert.equal(footageSpan({ start: 100, end: 200 }, 3600, 300, 60), null)
  })
})
