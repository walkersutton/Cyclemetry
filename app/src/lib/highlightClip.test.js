import { describe, it } from 'node:test'
import assert from 'node:assert/strict'
import {
  clipBounds,
  defaultClip,
  exportSeconds,
  footageSpan,
  hasClip,
  moveClipEdge,
} from './highlightClip.js'

describe('clipBounds', () => {
  it('is null without a clip', () => {
    assert.equal(clipBounds({ start: 0, end: 100 }, 100), null)
    assert.equal(hasClip({ start: 0, end: 100 }), false)
  })

  it('cuts the clip to the overlay window', () => {
    assert.deepEqual(
      clipBounds({ start: 10, end: 90, clip_start: 0, clip_end: 50 }, 100),
      { start: 10, end: 50, valid: true },
    )
  })

  it('fills a missing edge from the window', () => {
    assert.deepEqual(clipBounds({ start: 10, clip_start: 40 }, 100), {
      start: 40,
      end: 100,
      valid: true,
    })
  })

  it('flags a clip outside the window as invalid', () => {
    const b = clipBounds(
      { start: 10, end: 20, clip_start: 30, clip_end: 40 },
      100,
    )
    assert.equal(b.valid, false)
  })
})

describe('defaultClip', () => {
  it('starts at the playhead', () => {
    assert.deepEqual(defaultClip(100, 0, 3600), {
      clip_start: 100,
      clip_end: 130,
    })
  })

  it('slides back to fit before the window end', () => {
    assert.deepEqual(defaultClip(3590, 0, 3600), {
      clip_start: 3570,
      clip_end: 3600,
    })
  })

  it('covers a window shorter than the clip', () => {
    assert.deepEqual(defaultClip(5, 0, 12), { clip_start: 0, clip_end: 12 })
  })
})

describe('moveClipEdge', () => {
  const scene = { start: 0, end: 100, clip_start: 20, clip_end: 50 }
  it('keeps the start before the end', () => {
    assert.deepEqual(moveClipEdge(scene, 100, 'clip_start', 60), {
      clip_start: 49,
    })
  })
  it('keeps the end inside the window', () => {
    assert.deepEqual(moveClipEdge(scene, 100, 'clip_end', 500), {
      clip_end: 100,
    })
  })
  it('keeps the end after the start', () => {
    assert.deepEqual(moveClipEdge(scene, 100, 'clip_end', 5), { clip_end: 21 })
  })
})

describe('exportSeconds', () => {
  it('is the clip length at real time', () => {
    assert.equal(
      exportSeconds(
        { start: 0, end: 3600, clip_start: 60, clip_end: 90 },
        3600,
      ),
      30,
    )
  })
  it('is the window length without a clip', () => {
    assert.equal(exportSeconds({ start: 0, end: 3600 }, 3600), 3600)
  })
  it('keeps the clip share of a time-lapse', () => {
    const scene = { start: 0, end: 1000, target_duration: 10, clip_start: 500 }
    assert.equal(exportSeconds(scene, 1000), 5)
    // Stitched/real-time exports ignore the time-lapse.
    assert.equal(exportSeconds(scene, 1000, true), 500)
  })
})

describe('footageSpan', () => {
  it('overlaps the clip with the footage', () => {
    const scene = { start: 0, end: 3600, clip_start: 100, clip_end: 200 }
    assert.deepEqual(footageSpan(scene, 3600, 150, 600), {
      start: 150,
      end: 200,
    })
  })
  it('uses the window without a clip', () => {
    assert.deepEqual(footageSpan({ start: 0, end: 3600 }, 3600, 100, 60), {
      start: 100,
      end: 160,
    })
  })
  it('is null when the footage misses the clip', () => {
    const scene = { start: 0, end: 3600, clip_start: 100, clip_end: 200 }
    assert.equal(footageSpan(scene, 3600, 300, 60), null)
  })
})
