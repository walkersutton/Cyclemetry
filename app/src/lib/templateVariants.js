// Aspect-ratio layout variants. A template can carry extra layouts for other
// output shapes beside its main one:
//
//   "variants": [{ "width": 2160, "height": 3840, "elements": [ ... ] }]
//
// The renderer uses whichever layout's aspect ratio is closest to the output
// (render-core `apply_aspect_variant`). The editor keeps that layout as the
// active one (top-level scene size and elements) so the canvas edits what
// gets rendered; switching swaps the active layout with a stored variant.
//
// The output size alone decides which layout that is. A shape with no layout
// yet gets one fitted from the closest (`layoutForOutput`). It only becomes
// part of the template once it's edited: an untouched one is dropped again on
// leaving the shape or saving (`dropUntouchedLayout`).

import { scaleComposite } from './composites.js'

/** How far apart two aspect ratios are; 2:1 and 1:2 are as far from 1:1. */
export function aspectDistance(w1, h1, w2, h2) {
  if (!(w1 > 0 && h1 > 0 && w2 > 0 && h2 > 0)) return Infinity
  return Math.abs(Math.log(w1 / h1) - Math.log(w2 / h2))
}

/** True when the two sizes have the same shape (within 1%). */
export function sameAspect(w1, h1, w2, h2) {
  return aspectDistance(w1, h1, w2, h2) < 0.01
}

function validVariants(config) {
  return (config?.variants ?? []).filter(
    (v) => v?.width > 0 && v?.height > 0 && Array.isArray(v.elements),
  )
}

/**
 * Index into `variants` of the layout closest to the output, or -1 when the
 * active layout is already closest (it wins ties, as in the renderer).
 */
export function closestVariantIndex(config, outW, outH) {
  const s = config?.scene
  if (!s) return -1
  let best = -1
  let bestDist = aspectDistance(s.width, s.height, outW, outH)
  ;(config.variants ?? []).forEach((v, i) => {
    if (!(v?.width > 0 && v?.height > 0 && Array.isArray(v.elements))) return
    const d = aspectDistance(v.width, v.height, outW, outH)
    if (d + 1e-9 < bestDist) {
      best = i
      bestDist = d
    }
  })
  return best
}

/**
 * The config with the layout closest to the output made active. The layout
 * it replaces is stored as a variant, so nothing is lost. Returns the same
 * object when no switch is needed.
 */
export function activateClosestLayout(config, outW, outH) {
  const i = closestVariantIndex(config, outW, outH)
  if (i < 0) return config
  const chosen = config.variants[i]
  const previous = {
    width: config.scene.width,
    height: config.scene.height,
    elements: config.elements ?? [],
  }
  const variants = config.variants.map((v, j) => (j === i ? previous : v))
  return {
    ...config,
    scene: { ...config.scene, width: chosen.width, height: chosen.height },
    elements: chosen.elements,
    variants,
  }
}

/**
 * Put the layouts in one fixed order (widest first), so a template reads the
 * same whichever layout happens to be active. Used for "unsaved changes"
 * checks, not for saving.
 */
export function canonicalLayouts(config) {
  if (!validVariants(config).length) return config
  const layouts = [
    {
      width: config.scene.width,
      height: config.scene.height,
      elements: config.elements ?? [],
    },
    ...validVariants(config),
  ].sort((a, b) => b.width / b.height - a.width / a.height)
  const [first, ...rest] = layouts
  return {
    ...config,
    scene: { ...config.scene, width: first.width, height: first.height },
    elements: first.elements,
    variants: rest,
  }
}

/**
 * `elements` fitted from one layout size to another. Positions spread across
 * the new width and every element shrinks only as much as it must to fit, so
 * the result is a starting point to arrange, not a finished design. Element
 * ids stay the same, so groups keep working.
 */
function fitElements(elements, fromWidth, toWidth, sceneFontSize) {
  const sx = toWidth / fromWidth
  const k = Math.min(1, sx)
  return (elements ?? []).map((el) => {
    const scaled = { ...el, ...scaleComposite([el], k, sceneFontSize)[el.id] }
    if (typeof el.x === 'number') scaled.x = Math.round(el.x * sx)
    if (typeof el.y === 'number') scaled.y = el.y
    return scaled
  })
}

/**
 * Add a layout for the output's shape, fitted from the active one, and make
 * it active. The new layout keeps the authored height.
 */
export function addLayoutForAspect(config, outW, outH) {
  const s = config?.scene
  if (!s?.width || !s?.height || !(outW > 0 && outH > 0)) return config
  const height = s.height
  const width = Math.max(2, Math.round((height * outW) / outH / 2) * 2)
  return {
    ...config,
    scene: { ...s, width, height },
    elements: fitElements(config.elements, s.width, width, s.font_size),
    variants: [
      ...(config.variants ?? []),
      { width: s.width, height: s.height, elements: config.elements ?? [] },
    ],
  }
}

/**
 * The config without its active layout when that layout is exactly what
 * fitting another one produces, i.e. it was made for an output shape and
 * never edited. The layout it came from becomes active. Returns the same
 * object when there's nothing to drop.
 */
export function dropUntouchedLayout(config) {
  const s = config?.scene
  const active = JSON.stringify(config?.elements ?? [])
  const source = validVariants(config).find(
    (v) =>
      v.height === s.height &&
      !sameAspect(v.width, v.height, s.width, s.height) &&
      JSON.stringify(fitElements(v.elements, v.width, s.width, s.font_size)) ===
        active,
  )
  if (!source) return config
  const next = {
    ...config,
    scene: { ...s, width: source.width, height: source.height },
    elements: source.elements,
    variants: config.variants.filter((v) => v !== source),
  }
  if (next.variants.length === 0) delete next.variants
  return next
}

/**
 * The config with the layout for the output's shape active: the stored one
 * if there is one, else one fitted from the closest. Returns the same object
 * when the active layout already has that shape.
 */
export function layoutForOutput(config, outW, outH) {
  const s = config?.scene
  if (!s?.width || !s?.height || !(outW > 0 && outH > 0)) return config
  if (sameAspect(s.width, s.height, outW, outH)) return config
  const closest = activateClosestLayout(dropUntouchedLayout(config), outW, outH)
  const c = closest.scene
  if (sameAspect(c.width, c.height, outW, outH)) return closest
  const fitted = addLayoutForAspect(closest, outW, outH)
  // Shapes too thin for whole even pixels can't be matched; leave those be.
  return sameAspect(fitted.scene.width, fitted.scene.height, outW, outH)
    ? fitted
    : closest
}
