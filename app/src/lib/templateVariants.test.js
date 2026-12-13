import { describe, it } from 'node:test'
import assert from 'node:assert/strict'
import {
  activateClosestLayout,
  addLayoutForAspect,
  canonicalLayouts,
  closestVariantIndex,
  dropUntouchedLayout,
  layoutForOutput,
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

describe('layoutForOutput', () => {
  const base = { scene: { width: 3840, height: 2160 }, elements: wide }

  it('uses the stored layout for the shape', () => {
    assert.deepEqual(layoutForOutput(config, 1080, 1920).elements, tall)
  })
  it('returns the same config when the shape already fits', () => {
    assert.equal(layoutForOutput(base, 1920, 1080), base)
  })
  it('fits a layout for a new shape and settles', () => {
    const next = layoutForOutput(base, 1080, 1920)
    assert.equal(next.scene.width, 1216)
    assert.equal(layoutForOutput(next, 1080, 1920), next)
  })
  it('leaves no trace of shapes that were only looked at', () => {
    let c = base
    for (const [w, h] of [
      [1080, 1920],
      [1080, 1080],
      [1080, 1350],
      [1920, 1080],
    ])
      c = layoutForOutput(c, w, h)
    assert.deepEqual(c, base)
  })
  it('keeps an edited layout and brings it back', () => {
    const next = layoutForOutput(base, 1080, 1920)
    const moved = [{ ...next.elements[0], y: 999 }]
    const back = layoutForOutput({ ...next, elements: moved }, 1920, 1080)
    assert.deepEqual(back.elements, wide)
    assert.deepEqual(layoutForOutput(back, 1080, 1920).elements, moved)
  })
  it('settles on shapes too thin to match', () => {
    const next = layoutForOutput(base, 1, 1920)
    assert.equal(layoutForOutput(next, 1, 1920), next)
  })
})

describe('dropUntouchedLayout', () => {
  it('keeps authored layouts', () => {
    assert.equal(dropUntouchedLayout(config), config)
  })
  it('drops a fitted layout, so saving keeps only the original', () => {
    const base = { scene: { width: 3840, height: 2160 }, elements: wide }
    assert.deepEqual(
      dropUntouchedLayout(layoutForOutput(base, 1080, 1920)),
      base,
    )
  })
})
