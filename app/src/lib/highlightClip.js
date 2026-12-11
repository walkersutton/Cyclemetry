// Highlight clips: export a short part of the ride while the charts keep the
// whole overlay window. `scene.clip_start` / `scene.clip_end` are ride
// seconds (same axis as `scene.start` / `scene.end`). The renderer resamples
// the whole window — so course maps, elevation profiles and other plots draw
// all of it — and only encodes the frames inside the clip.

/** Default length of a new highlight clip, in seconds. */
export const DEFAULT_CLIP_SECONDS = 30

/**
 * The overlay window `[start, end]` in ride seconds.
 * @param {{start?: number, end?: number}} scene
 * @param {number} timelineDuration full activity length in seconds
 */
export function windowBounds(scene, timelineDuration) {
  const start = scene?.start ?? 0
  const end = scene?.end ?? timelineDuration
  return { start, end }
}

/** True when the scene has a highlight clip set. */
export function hasClip(scene) {
  return scene?.clip_start != null || scene?.clip_end != null
}

/**
 * The clip's bounds cut to the overlay window, or null when no clip is set.
 * `valid` is false when the clip is empty or lies outside the window — the
 * render would have nothing to export.
 */
export function clipBounds(scene, timelineDuration) {
  if (!hasClip(scene)) return null
  const win = windowBounds(scene, timelineDuration)
  const start = Math.max(win.start, scene.clip_start ?? win.start)
  const end = Math.min(win.end, scene.clip_end ?? win.end)
  return { start, end, valid: end > start }
}

/**
 * A new clip around the playhead: DEFAULT_CLIP_SECONDS long, starting at the
 * playhead, slid back if it would run past the window's end, and cut to the
 * window when the window is shorter than the clip. Whole seconds.
 */
export function defaultClip(
  playhead,
  windowStart,
  windowEnd,
  length = DEFAULT_CLIP_SECONDS,
) {
  const span = windowEnd - windowStart
  if (!(span > 0)) return { clip_start: windowStart, clip_end: windowEnd }
  const len = Math.min(length, span)
  let start = Math.round(
    Math.max(windowStart, Math.min(playhead ?? windowStart, windowEnd)),
  )
  if (start + len > windowEnd) start = windowEnd - len
  start = Math.max(windowStart, start)
  return { clip_start: start, clip_end: Math.min(windowEnd, start + len) }
}

/**
 * Move one end of the clip, keeping it at least `minLength` seconds long and
 * inside the window. Returns the scene fields to update.
 * @param {'clip_start' | 'clip_end'} field
 */
export function moveClipEdge(
  scene,
  timelineDuration,
  field,
  value,
  minLength = 1,
) {
  const win = windowBounds(scene, timelineDuration)
  const cur = clipBounds(scene, timelineDuration) ?? {
    start: win.start,
    end: win.end,
  }
  if (field === 'clip_start') {
    const hi = Math.max(win.start, cur.end - minLength)
    return { clip_start: Math.max(win.start, Math.min(value, hi)) }
  }
  const lo = Math.min(win.end, cur.start + minLength)
  return { clip_end: Math.min(win.end, Math.max(value, lo)) }
}

/**
 * Length of the exported video in seconds. A time-lapse squeezes the window
 * into `target_duration` (stitched exports ignore it, as the renderer does);
 * a clip then keeps its share of that output.
 * @param {object} scene
 * @param {number} timelineDuration
 * @param {boolean} [realTime] true for exports that ignore the time-lapse
 */
export function exportSeconds(scene, timelineDuration, realTime = false) {
  const win = windowBounds(scene, timelineDuration)
  const span = win.end - win.start
  if (!(span > 0)) return 0
  const clip = clipBounds(scene, timelineDuration)
  const len = clip ? Math.max(0, clip.end - clip.start) : span
  const td = scene?.target_duration
  if (!realTime && td > 0) return (td * len) / span
  return len
}

/**
 * Export span for a video-backed export (stitched or social clip with
 * footage): the part of the clip (or of the whole window, with no clip) that
 * the footage covers. Returns null when they don't overlap.
 * @param {object} scene
 * @param {number} timelineDuration
 * @param {number} videoStart footage start on the ride-time axis
 * @param {number} videoDuration footage length in seconds
 */
export function footageSpan(
  scene,
  timelineDuration,
  videoStart,
  videoDuration,
) {
  const clip = clipBounds(scene, timelineDuration)
  const base = clip ?? windowBounds(scene, timelineDuration)
  const start = Math.max(base.start, videoStart)
  const end = Math.min(base.end, videoStart + (videoDuration ?? 0))
  return end > start ? { start, end } : null
}
