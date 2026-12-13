// How much of the ride an export covers, and how long the video comes out.
// Times are ride seconds, the same axis as `scene.start` / `scene.end`.

/**
 * The overlay window `[start, end]` in ride seconds.
 * @param {{start?: number, end?: number}} scene
 * @param {number} timelineDuration full activity length in seconds
 */
export function windowBounds(scene, timelineDuration) {
  return { start: scene?.start ?? 0, end: scene?.end ?? timelineDuration }
}

/**
 * Length of the exported video in seconds. A time-lapse squeezes the window
 * into `target_duration`; exports with footage ignore it, as the renderer does.
 * @param {object} scene
 * @param {number} timelineDuration
 * @param {boolean} [realTime] true for exports that ignore the time-lapse
 */
export function exportSeconds(scene, timelineDuration, realTime = false) {
  const { start, end } = windowBounds(scene, timelineDuration)
  if (!(end > start)) return 0
  const td = scene?.target_duration
  return !realTime && td > 0 ? td : end - start
}

/**
 * The part of the overlay window that the footage covers, for exports with
 * footage behind the overlay. Returns null when they don't overlap.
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
  const win = windowBounds(scene, timelineDuration)
  const start = Math.max(win.start, videoStart)
  const end = Math.min(win.end, videoStart + (videoDuration ?? 0))
  return end > start ? { start, end } : null
}
