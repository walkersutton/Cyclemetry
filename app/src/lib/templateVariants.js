// Aspect-ratio layout variants. A template can carry extra layouts for other
// output shapes beside its main one:
//
//   "variants": [{ "width": 2160, "height": 3840, "elements": [ ... ] }]
//
// The renderer uses whichever layout's aspect ratio is closest to the output
// (render-core `apply_aspect_variant`). The editor keeps that layout as the
// active one (top-level scene size and elements) so the canvas edits what
// gets rendered; switching swaps the active layout with a stored variant.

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

/** A short name for an aspect ratio, e.g. "16:9", "9:16", "1:1". */
export function aspectLabel(w, h) {
  if (!(w > 0 && h > 0)) return ''
  const known = [
    [16, 9],
    [9, 16],
    [1, 1],
    [4, 5],
    [5, 4],
    [4, 3],
    [3, 4],
    [21, 9],
  ]
  for (const [a, b] of known) if (sameAspect(w, h, a, b)) return `${a}:${b}`
  const r = w / h
  return r >= 1 ? `${r.toFixed(2)}:1` : `1:${(1 / r).toFixed(2)}`
}

function validVariants(config) {
  return (config?.variants ?? []).filter(
    (v) => v?.width > 0 && v?.height > 0 && Array.isArray(v.elements),
  )
}

/** Every layout's size, active one first. */
export function layoutSizes(config) {
  if (!config?.scene) return []
  return [
    { width: config.scene.width, height: config.scene.height, active: true },
    ...validVariants(config).map((v) => ({
      width: v.width,
      height: v.height,
      active: false,
    })),
  ]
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
 * Add a layout for the output's shape, built from the active one, and make
 * it active. The new layout keeps the authored height; positions spread
 * across the new width and every element shrinks only as much as it must
 * to fit, so the result is a starting point to arrange, not a finished
 * design. Element ids stay the same, so groups keep working.
 */
export function addLayoutForAspect(config, outW, outH) {
  const s = config?.scene
  if (!s?.width || !s?.height || !(outW > 0 && outH > 0)) return config
  const height = s.height
  const width = Math.max(2, Math.round((height * outW) / outH / 2) * 2)
  const sx = width / s.width
  const k = Math.min(1, sx)
  const elements = (config.elements ?? []).map((el) => {
    const scaled = { ...el, ...scaleComposite([el], k, s.font_size)[el.id] }
    if (typeof el.x === 'number') scaled.x = Math.round(el.x * sx)
    if (typeof el.y === 'number') scaled.y = el.y
    return scaled
  })
  return {
    ...config,
    scene: { ...s, width, height },
    elements,
    variants: [
      ...(config.variants ?? []),
      { width: s.width, height: s.height, elements: config.elements ?? [] },
    ],
  }
}

/** Drop the stored variant at `index` (not the active layout). */
export function removeVariant(config, index) {
  const variants = (config?.variants ?? []).filter((_, i) => i !== index)
  const next = { ...config, variants }
  if (variants.length === 0) delete next.variants
  return next
}
