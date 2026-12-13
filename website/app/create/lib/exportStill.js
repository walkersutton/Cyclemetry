// Client-side still export: one frame of the same composite the video export walks —
// background frame under the overlay frame that's due at that point on the
// timeline — encoded straight off a canvas.

import { renderOverlayFrame } from './engine'
import { compositeFrame } from './background'
import { overlayFrameAt } from './timeline'

/** Image types on offer. */
export const STILL_FORMATS = {
  png: { label: 'PNG', hint: 'Sharpest, but a larger file.', mime: 'image/png' },
  jpg: { label: 'JPG', hint: 'Smaller file, quick to share.', mime: 'image/jpeg' },
}

/**
 * Render output frame `frame` and return it as a Blob in `format`, a key of
 * STILL_FORMATS. Same frame the
 * preview shows at that playhead position, at full output resolution.
 */
export async function exportStill({ mod, format, timeline, background, frame }) {
  const { width, height, fps } = timeline

  const canvas = new OffscreenCanvas(width, height)
  const ctx = canvas.getContext('2d')

  const overlayIdx = overlayFrameAt(timeline, frame)
  let overlayCanvas = null
  if (overlayIdx >= 0) {
    const pixels = new ImageData(width, height)
    renderOverlayFrame(mod, overlayIdx, pixels)
    overlayCanvas = new OffscreenCanvas(width, height)
    overlayCanvas.getContext('2d').putImageData(pixels, 0, 0)
  }

  const sample =
    background?.kind === 'video' ? await background.sink.getSample(frame / fps) : null
  compositeFrame(ctx, width, height, background, sample, overlayCanvas)
  sample?.close()

  return canvas.convertToBlob({ type: STILL_FORMATS[format].mime, quality: 0.92 })
}
