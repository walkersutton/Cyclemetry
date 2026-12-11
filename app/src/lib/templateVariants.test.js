import { describe, it } from 'node:test'
import assert from 'node:assert/strict'
import {
  activateClosestLayout,
  addLayoutForAspect,
  aspectLabel,
  canonicalLayouts,
  closestVariantIndex,
} from './templateVariants.js'

const wide = [{ type: 'label', id: 'label-0', text: 'Wide', x: 1000, y: 100 }]
const tall = [{ type: 'label', id: 'label-0', text: 'Tall', x: 200, y: 3000 }]
const config = {
  scene: { width: 3840, height: 2160, fps: 30 },
  elements: wide,
  variants: [{ width: 2160, height: 3840, elements: tall }],
}

describe('closestVariantIndex', () => {
  it('keeps the active layout when it fits', () => {
    assert.equal(closestVariantIndex(config, 1920, 1080), -1)
  })
  it('finds the vertical variant for a vertical output', () => {
    assert.equal(closestVariantIndex(config, 1080, 1920), 0)
  })
  it('keeps the active layout on a tie', () => {
    // 1:1 is as far from 16:9 as from 9:16.
    assert.equal(closestVariantIndex(config, 1080, 1080), -1)
  })
})

describe('activateClosestLayout', () => {
  it('swaps the vertical layout in and keeps the wide one', () => {
    const next = activateClosestLayout(config, 1080, 1920)
    assert.equal(next.scene.width, 2160)
    assert.equal(next.scene.height, 3840)
    assert.equal(next.scene.fps, 30)
    assert.deepEqual(next.elements, tall)
    assert.deepEqual(next.variants, [
      { width: 3840, height: 2160, elements: wide },
    ])
    // And back again.
    const back = activateClosestLayout(next, 3840, 2160)
    assert.deepEqual(back.elements, wide)
  })
  it('returns the same config when nothing changes', () => {
    assert.equal(activateClosestLayout(config, 1920, 1080), config)
  })
})

describe('canonicalLayouts', () => {
  it('reads the same whichever layout is active', () => {
    const swapped = activateClosestLayout(config, 1080, 1920)
    assert.deepEqual(canonicalLayouts(swapped), canonicalLayouts(config))
  })
})

describe('addLayoutForAspect', () => {
  it('adds a 9:16 layout built from the active one', () => {
    const base = { scene: { width: 3840, height: 2160 }, elements: wide }
    const next = addLayoutForAspect(base, 1080, 1920)
    assert.equal(next.scene.height, 2160)
    assert.equal(next.scene.width, 1216)
    assert.equal(next.elements[0].x, Math.round(1000 * (1216 / 3840)))
    assert.equal(next.elements[0].y, 100)
    assert.equal(next.elements[0].id, 'label-0')
    assert.deepEqual(next.variants, [
      { width: 3840, height: 2160, elements: wide },
    ])
  })
})

describe('aspectLabel', () => {
  it('names common shapes', () => {
    assert.equal(aspectLabel(3840, 2160), '16:9')
    assert.equal(aspectLabel(1080, 1920), '9:16')
    assert.equal(aspectLabel(1080, 1080), '1:1')
  })
})
