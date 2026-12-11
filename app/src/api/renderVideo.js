import * as backend from './backend.js'
import { exportBitsPerPixelSecond } from '../lib/utils.js'
import { videoStartOnAxis } from '../lib/videoAlignment.js'
import { clipBounds, exportSeconds, footageSpan } from '../lib/highlightClip.js'

const ETA_REANCHOR_MS = 30_000
const ETA_MIN_SAMPLE_SECONDS = 5
const ETA_MAX_UPWARD_ADJUST_SECONDS = 15

export default async function renderVideo(state) {
  const { gpxFilename, outputDir, outputWidth, outputHeight, exportFormat } =
    state
  // renderConfig = the working template plus app-level settings (unit system)
  // that are injected at render time but never saved into the template.
  const config = state.renderConfig
  if (!config?.scene) throw new Error('No valid config available')
  if (!gpxFilename) throw new Error('No GPX file selected')
  const start = config.scene.start ?? 0
  const end = config.scene.end ?? state.timelineDuration
  if (start >= end)
    throw new Error(
      `Timeline start (${start}s) must be less than end (${end}s) — fix the timeline range before rendering`,
    )

  const fps = config.scene.fps ?? 30

  // Highlight clip: only this part is exported, while maps and charts still
  // draw the whole start..end window.
  const clip = clipBounds(config.scene, state.timelineDuration)
  if (clip && !clip.valid)
    throw new Error(
      'The highlight clip is outside the timeline range. Move the clip inside the range, or turn it off.',
    )

  // Stitched export: composite the overlay onto the reference video. The
  // export window is the overlap of the scene range (or the highlight clip)
  // and the video's extent on the timeline, so the overlay and footage cover
  // the same wall-clock span.
  let renderConfig = config
  let stitch = null
  const video = state.video
  const hasFootage = !!video?.path && !video.missing
  // A social clip puts the footage behind the overlay when the footage covers
  // the export; otherwise it renders on black.
  const socialSpan =
    exportFormat === 'social' && hasFootage
      ? footageSpan(
          config.scene,
          state.timelineDuration,
          videoStartOnAxis(state.gpxStartTime, video),
          video.duration,
        )
      : null
  if (exportFormat === 'stitched' || socialSpan) {
    if (!hasFootage)
      throw new Error('Stitched export needs a video — load one first')
    const videoStart = videoStartOnAxis(state.gpxStartTime, video)
    const span = footageSpan(
      config.scene,
      state.timelineDuration,
      videoStart,
      video.duration,
    )
    if (!span)
      throw new Error(
        clip
          ? 'The highlight clip does not overlap the video. Move the clip or the video on the timeline.'
          : 'The export range does not overlap the video — adjust the timeline range or move the video on the timeline',
      )
    // With a clip, keep start/end so the charts keep their context and cut
    // the clip to the footage; without one, the window itself is cut.
    const scene = clip
      ? { ...config.scene, clip_start: span.start, clip_end: span.end }
      : { ...config.scene, start: span.start, end: span.end }
    renderConfig = { ...config, scene }
    stitch = { videoPath: video.path, videoIn: span.start - videoStart }
  }
  const outputSeconds = exportSeconds(
    renderConfig.scene,
    state.timelineDuration,
    stitch != null,
  )

  state.renderProgress = {
    current: 0,
    total: 0,
    percent: 0,
    status: 'starting',
    estimatedSecondsRemaining: null,
    overlaySecondsRendered: 0,
    overlayTotalSeconds: 0,
  }
  state.renderingVideo = true

  try {
    const startData = await backend.nativeStartRender(
      renderConfig,
      gpxFilename,
      outputDir,
      outputWidth,
      outputHeight,
      exportFormat,
      stitch,
      state.riderWeightKg,
      // Full-frame only applies to transparent overlays; stitched always
      // composites to full canvas, so force it off there.
      exportFormat === 'stitched' || exportFormat === 'social'
        ? false
        : state.exportFullFrame,
    )
    const outputPath = startData.output_path

    await new Promise((resolve, reject) => {
      const t0 = Date.now()
      let etaAnchorRemaining = null
      let etaAnchorAt = null
      let etaLastReanchorAt = 0

      function currentEta(now) {
        if (etaAnchorRemaining == null || etaAnchorAt == null) return null
        return Math.max(
          0,
          Math.round(etaAnchorRemaining - (now - etaAnchorAt) / 1000),
        )
      }

      function reanchorEta(rawRemaining, now) {
        const shown = currentEta(now)
        let next = rawRemaining

        if (shown != null) {
          if (rawRemaining > shown) {
            next = Math.min(
              shown + ETA_MAX_UPWARD_ADJUST_SECONDS,
              Math.round(shown * 0.8 + rawRemaining * 0.2),
            )
          } else {
            next = Math.round(shown * 0.35 + rawRemaining * 0.65)
          }
        }

        etaAnchorRemaining = next
        etaAnchorAt = now
        etaLastReanchorAt = now
      }

      const iv = setInterval(async () => {
        try {
          const now = Date.now()
          const p = await backend.nativeGetProgress()
          const elapsed = (now - t0) / 1000
          const rate = elapsed > 0 ? p.frames_rendered / elapsed : 0
          const rawRemaining =
            elapsed >= ETA_MIN_SAMPLE_SECONDS && rate > 0
              ? Math.round((p.total_frames - p.frames_rendered) / rate)
              : null
          // While paused for low disk, elapsed time keeps growing with no
          // frames rendered, so the measured rate is garbage — hold the ETA
          // anchor and let it re-establish after the render resumes.
          if (
            rawRemaining != null &&
            !p.paused_low_disk &&
            (etaAnchorRemaining == null ||
              now - etaLastReanchorAt >= ETA_REANCHOR_MS)
          ) {
            reanchorEta(rawRemaining, now)
          }
          const pct =
            p.total_frames > 0
              ? Math.round((p.frames_rendered / p.total_frames) * 100)
              : 0
          state.renderProgress = {
            current: p.frames_rendered,
            total: p.total_frames,
            percent: pct,
            status: p.paused_low_disk ? 'paused-low-disk' : 'rendering',
            estimatedSecondsRemaining: currentEta(now),
            // Overlay timeline position (NOT wall-clock): how much of the
            // overlay's own duration has been rendered, so the user can sanity
            // -check the render length while it runs.
            overlaySecondsRendered: p.frames_rendered / fps,
            overlayTotalSeconds: p.total_frames / fps,
          }
          if (!p.is_running) {
            clearInterval(iv)
            if (p.error) reject(new Error(p.error))
            else {
              if (p.frames_rendered > 0 && elapsed > 0) {
                state.recordRenderFps(exportFormat, p.frames_rendered / elapsed)
              }
              resolve()
            }
          }
        } catch (err) {
          clearInterval(iv)
          reject(err)
        }
      }, 200)
    })

    try {
      const info = await backend.fileSize(outputPath)
      const bitsPerPixelSecond = exportBitsPerPixelSecond(
        info.bytes,
        outputWidth,
        outputHeight,
        fps,
        outputSeconds,
      )
      state.recordExportSizeEstimate(bitsPerPixelSecond, exportFormat)
    } catch {
      /* file-size calibration is best-effort */
    }

    try {
      await backend.openVideo(outputPath)
    } catch {
      /* open is best-effort */
    }
    return { success: true, filename: outputPath }
  } catch (error) {
    if (error.message?.toLowerCase().includes('cancelled')) {
      return { success: false, cancelled: true }
    }
    throw error
  } finally {
    state.renderingVideo = false
    state.renderProgress = {
      current: 0,
      total: 0,
      percent: 0,
      status: 'idle',
      estimatedSecondsRemaining: null,
      overlaySecondsRendered: 0,
      overlayTotalSeconds: 0,
    }
  }
}
