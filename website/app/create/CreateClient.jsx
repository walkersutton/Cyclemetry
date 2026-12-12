'use client'

import { useEffect, useRef, useState } from 'react'
import {
  loadEngine,
  writeFile,
  initSession,
  renderOverlayFrame,
  retimeTemplate,
} from './lib/engine'
import {
  loadBackground,
  releaseBackground,
  compositeFrame,
  MAX_CLIP_SECONDS,
} from './lib/background'
import { exportMp4, ExportCanceled } from './lib/exportVideo'
import { exportPng } from './lib/exportStill'
import Dock from './Dock'
import RideTile from './RideTile'
import Sheet, { PHONE, WIDE } from './Sheet'
import {
  buildTimeline,
  overlayFrameAt,
  MIN_OVERLAY_SECONDS,
  MAX_OVERLAY_SECONDS,
} from './lib/timeline'

// The overlay pipeline (same Rust/Skia engine as the desktop app) runs in wasm;
// the background clip is decoded and the finished mp4 encoded with WebCodecs.
// Nothing leaves the device.
//
// Nothing is rendered until a ride is loaded: before that the page is a template
// picker, and the stage shows the chosen template's preview rather than a demo
// ride that isn't the user's.

const MANIFEST_URL = '/create/manifest.json'

/** Templates are authored at 4K; render the web export at 1080 on the long edge. */
const MAX_EDGE = 1920

function outputSize({ width, height }) {
  const scale = MAX_EDGE / Math.max(width, height)
  const even = (n) => Math.round((n * scale) / 2) * 2 // odd dimensions break encoders
  return { width: even(width), height: even(height) }
}

/** The template's own animation length, used when there's no clip to match. */
function templateSeconds(templateText) {
  const scene = JSON.parse(templateText).scene
  return clampOverlay(scene.target_duration ?? 5)
}

function clampOverlay(seconds, ceiling = MAX_OVERLAY_SECONDS) {
  return Math.min(Math.max(seconds, MIN_OVERLAY_SECONDS), ceiling)
}

/**
 * The render core picks its parser from the file extension, so the ride has to
 * land in the wasm filesystem under the right one. Trust the bytes first (an
 * imported ride's name is whatever its owner typed): a FIT file carries ".FIT"
 * at bytes 8–11, and TCX is XML that opens a TrainingCenterDatabase. Failing
 * that, go by the name, then assume GPX.
 */
const RIDE_EXTENSIONS = ['gpx', 'fit', 'tcx']

function rideExtension(name, bytes) {
  if (bytes.length >= 12 && String.fromCharCode(...bytes.subarray(8, 12)) === '.FIT') return 'fit'
  const head = new TextDecoder().decode(bytes.subarray(0, 4096))
  if (head.includes('TrainingCenterDatabase')) return 'tcx'
  if (head.includes('<gpx')) return 'gpx'
  const ext = name.split('.').pop()?.toLowerCase()
  return RIDE_EXTENSIONS.includes(ext) ? ext : 'gpx'
}

function formatClock(seconds) {
  const s = Math.round(seconds)
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`
}

/** Timecode for the transport readout: m:ss.t */
function formatTime(seconds) {
  const tenths = Math.max(0, Math.round(seconds * 10))
  const s = Math.floor(tenths / 10)
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}.${tenths % 10}`
}

/**
 * Keys typed into a field belong to it, not to the editor's shortcuts. Space
 * also belongs to a focused button or link, which it presses.
 */
function ownsKey(el, key) {
  const fields = 'input, textarea, select, [contenteditable="true"]'
  return !!el?.closest?.(key === ' ' ? `${fields}, button, a` : fields)
}

function formatSize(bytes) {
  return bytes > 1e6 ? `${(bytes / 1e6).toFixed(1)} MB` : `${Math.round(bytes / 1e3)} KB`
}

function UploadTile({ label, hint, accept, file, onPick, onClear, disabled, openRef }) {
  const inputRef = useRef(null)
  const [dragging, setDragging] = useState(false)

  // Lets the phone dock open this same picker.
  useEffect(() => {
    if (openRef) openRef.current = () => inputRef.current?.click()
  }, [openRef])

  return (
    <div
      className={`tile${dragging ? ' tile-drag' : ''}${disabled ? ' tile-off' : ''}`}
      onDragOver={(e) => {
        e.preventDefault()
        setDragging(true)
      }}
      onDragLeave={() => setDragging(false)}
      onDrop={(e) => {
        e.preventDefault()
        setDragging(false)
        const dropped = e.dataTransfer.files?.[0]
        if (dropped && !disabled) onPick(dropped)
      }}
    >
      <button
        type="button"
        className="tile-hit"
        disabled={disabled}
        onClick={() => inputRef.current?.click()}
      >
        <span className="tile-text">
          <span className="tile-label">{file ? file : label}</span>
          <span className="tile-hint">
            {file ? (
              <>
                <span className="phone-only">Tap to replace</span>
                <span className="wide-only">Click or drop a file to replace</span>
              </>
            ) : (
              hint
            )}
          </span>
        </span>
        <span className="tile-cta">{file ? 'Change' : 'Choose'}</span>
      </button>

      {file && onClear && (
        <button
          type="button"
          className="tile-clear"
          onClick={onClear}
          aria-label={`Remove ${file}`}
        >
          Remove
        </button>
      )}

      <input
        ref={inputRef}
        type="file"
        accept={accept}
        hidden
        onChange={(e) => {
          const picked = e.target.files?.[0]
          e.target.value = '' // let the same file be re-picked
          if (picked) onPick(picked)
        }}
      />
    </div>
  )
}

/**
 * One track for the whole clip, with the overlay's animation window drawn on it:
 * drag either handle to retime the ends, drag the window itself to slide it. The
 * playhead rides the same track, so there is a single place to read the timing.
 *
 * The two gestures live in separate bands so they can't fight: retiming happens
 * on the track itself, scrubbing in the strip above it (where the playhead is).
 */
function RangeBar({
  domain,
  start,
  end,
  minLength,
  maxLength,
  lockStart,
  disabled,
  headRef,
  onChange,
  onSeek,
}) {
  const trackRef = useRef(null)
  const dragRef = useRef(null)
  const [grabbed, setGrabbed] = useState(null)

  const pct = (t) => `${(t / domain) * 100}%`

  function timeAt(clientX) {
    const rect = trackRef.current.getBoundingClientRect()
    const t = ((clientX - rect.left) / rect.width) * domain
    return Math.min(Math.max(t, 0), domain)
  }

  function begin(e, handle) {
    if (disabled) return
    e.preventDefault()
    e.currentTarget.setPointerCapture(e.pointerId)
    const anchor = handle === 'end' ? end : start
    dragRef.current = { handle, grab: timeAt(e.clientX) - anchor }
    setGrabbed(handle)
  }

  // Emits (start, length) rather than two endpoints: sliding the window reuses
  // the current length untouched, so a pure slide can't drift the overlay's
  // duration by a rounding step and force a wasm rebuild.
  function move(e) {
    const drag = dragRef.current
    if (!drag) return
    const clamp = (v, lo, hi) => Math.min(Math.max(v, lo), hi)
    const t = Math.round((timeAt(e.clientX) - drag.grab) * 10) / 10 // 0.1s grid
    const length = end - start

    if (drag.handle === 'start') {
      const next = clamp(t, Math.max(0, end - maxLength), end - minLength)
      onChange(next, end - next)
    } else if (drag.handle === 'end') {
      const next = clamp(t, start + minLength, Math.min(domain, start + maxLength))
      onChange(start, next - start)
    } else {
      const next = clamp(t, 0, domain - length)
      onChange(next, length)
    }
  }

  function release() {
    dragRef.current = null
    setGrabbed(null)
  }

  const grip = (handle) => ({
    onPointerDown: (e) => begin(e, handle),
    onPointerMove: move,
    onPointerUp: release,
    onPointerCancel: release,
  })

  // The scrub strip jumps to wherever it's pressed, then tracks the pointer —
  // no grab offset, since the playhead is a hairline you aim at, not a knob.
  const seekBand = {
    onPointerDown: (e) => {
      if (disabled) return
      e.preventDefault()
      e.currentTarget.setPointerCapture(e.pointerId)
      dragRef.current = { handle: 'seek' }
      onSeek(timeAt(e.clientX))
    },
    onPointerMove: (e) => {
      if (dragRef.current?.handle === 'seek') onSeek(timeAt(e.clientX))
    },
    onPointerUp: release,
    onPointerCancel: release,
  }

  return (
    <div className={`scrub${disabled ? ' scrub-off' : ''}`}>
      <div ref={trackRef} className="scrub-track">
        <div className="scrub-seek" {...seekBand} />
        <span ref={headRef} className="scrub-head" aria-hidden="true" />
        <div
          className={`scrub-window${grabbed === 'window' ? ' scrub-live' : ''}`}
          style={{ left: pct(start), width: pct(end - start) }}
          {...grip('window')}
        />
        {!lockStart && (
          <div
            className={`scrub-grip${grabbed === 'start' ? ' scrub-live' : ''}`}
            style={{ left: pct(start) }}
            role="slider"
            aria-label="Overlay start"
            aria-valuenow={Number(start.toFixed(1))}
            {...grip('start')}
          />
        )}
        <div
          className={`scrub-grip${grabbed === 'end' ? ' scrub-live' : ''}`}
          style={{ left: pct(end) }}
          role="slider"
          aria-label="Overlay end"
          aria-valuenow={Number(end.toFixed(1))}
          {...grip('end')}
        />
      </div>
    </div>
  )
}

export default function CreateClient() {
  const canvasRef = useRef(null)
  const overlayRef = useRef(null)
  const pixelsRef = useRef(null)
  const modRef = useRef(null)
  const baseTemplateRef = useRef(null)
  const backgroundRef = useRef(null)
  const rideRef = useRef(null) // { path, name } of the ride the session was built from
  const pendingRideRef = useRef(null) // a picked ride that hasn't parsed yet
  const drawTokenRef = useRef(0)
  const cancelRef = useRef(false)
  const bootedRef = useRef(false)
  const headRef = useRef(null)
  const clockRef = useRef(null) // the transport's timecode, written per frame like the playhead
  const liveRef = useRef({}) // the latest handlers, for listeners bound once on window
  const dragDepthRef = useRef(0)
  const gpxOpenRef = useRef(null) // opens the ride tile's file picker from the stage
  const bgOpenRef = useRef(null) // opens the background's file picker from the dock
  const domainRef = useRef(MAX_OVERLAY_SECONDS)
  const timelineRef = useRef(null)
  const lastOverlayRef = useRef(-1)
  const playRef = useRef({ raf: 0, startedAt: 0, lastIdx: -1, drawing: false })

  const [engineReady, setEngineReady] = useState(false)
  const [templates, setTemplates] = useState([])
  const [templateId, setTemplateId] = useState(null)
  const [session, setSession] = useState(null) // null until a ride is loaded
  const [clipSeconds, setClipSeconds] = useState(null) // null unless a video is loaded
  const [overlaySeconds, setOverlaySeconds] = useState(null)
  const [startSeconds, setStartSeconds] = useState(0)
  const [revision, setRevision] = useState(0) // bumped when the ride or background changes
  const [playing, setPlaying] = useState(true)
  const [mode, setMode] = useState('video') // what Export produces: 'video' | 'still'
  const [headFrame, setHeadFrame] = useState(0) // the paused playhead; the frame a still exports
  const [gpxName, setGpxName] = useState(null)
  const [bgName, setBgName] = useState(null)
  const [trimmedFrom, setTrimmedFrom] = useState(null) // full length of a clip we cut to the cap
  const [trimNotice, setTrimNotice] = useState(false) // phones: the cut also shows once as a notice
  const [panel, setPanel] = useState(null) // the dock panel open on phones; wider screens show them all
  const [dropping, setDropping] = useState(false) // a GPX is hovering over the empty stage
  const [windowDrag, setWindowDrag] = useState(false) // desktop: a file is over the window
  const [status, setStatus] = useState('Starting render engine…')
  const [error, setError] = useState(null)
  const [busy, setBusy] = useState(true)
  const [progress, setProgress] = useState(null)
  const [result, setResult] = useState(null)

  const template = templates.find((t) => t.id === templateId) ?? null
  const timeline = session ? buildTimeline(session, clipSeconds, startSeconds) : null
  timelineRef.current = timeline

  /** Size the canvases to the session's output, which the template decides. */
  function sizeCanvases(w, h) {
    overlayRef.current.width = w
    overlayRef.current.height = h
    pixelsRef.current = new ImageData(w, h)
    canvasRef.current.width = w
    canvasRef.current.height = h
    lastOverlayRef.current = -1
  }

  /** Draw output frame `i` — background at i/fps, overlay at its own offset clock. */
  async function drawPreview(i) {
    const token = ++drawTokenRef.current
    const mod = modRef.current
    const canvas = canvasRef.current
    const tl = timelineRef.current
    if (!mod || !canvas || !tl) return

    const overlayIdx = overlayFrameAt(tl, i)
    if (overlayIdx >= 0 && overlayIdx !== lastOverlayRef.current) {
      renderOverlayFrame(mod, overlayIdx, pixelsRef.current)
      overlayRef.current.getContext('2d').putImageData(pixelsRef.current, 0, 0)
    }
    lastOverlayRef.current = overlayIdx

    const bg = backgroundRef.current
    const sample = bg?.kind === 'video' ? await bg.sink.getSample(i / tl.fps) : null
    if (token !== drawTokenRef.current) {
      sample?.close()
      return // a newer draw already won
    }
    compositeFrame(
      canvas.getContext('2d'),
      tl.width,
      tl.height,
      bg,
      sample,
      overlayIdx >= 0 ? overlayRef.current : null,
    )
    sample?.close()

    if (headRef.current) {
      headRef.current.style.left = `${(i / tl.fps / domainRef.current) * 100}%`
    }
    if (clockRef.current) clockRef.current.textContent = formatTime(i / tl.fps)
  }

  function rewind() {
    playRef.current.startedAt = performance.now()
    playRef.current.lastIdx = -1
    lastOverlayRef.current = -1
    setHeadFrame(0)
  }

  /** Resume the loop from the frame on screen rather than snapping back to 0. */
  function resume() {
    const held = Math.max(playRef.current.lastIdx, 0)
    playRef.current.startedAt = performance.now() - (held / timelineRef.current.fps) * 1000
    setPlaying(true)
  }

  /** Park the playhead on a frame. Scrubbing takes over from the loop. */
  function seekFrame(target) {
    const tl = timelineRef.current
    if (!tl) return
    const frame = Math.min(Math.max(Math.round(target), 0), tl.totalFrames - 1)
    playRef.current.lastIdx = frame
    setPlaying(false)
    setHeadFrame(frame) // the paused-draw effect paints it
  }

  function seekTo(seconds) {
    const tl = timelineRef.current
    if (tl) seekFrame(seconds * tl.fps)
  }

  /** The frame on screen, whether the loop or the playhead put it there. */
  function currentFrame() {
    return playing ? Math.max(playRef.current.lastIdx, 0) : headFrame
  }

  /** Both ends of the overlay window come from the one scrub bar. */
  function setRange(start, length) {
    setStartSeconds(start)
    setOverlaySeconds(length)
    rewind()
  }

  // Rebuild the wasm scene whenever the ride, the background, or the overlay's
  // length changes — the length lives in the template, so it needs a re-init.
  // Debounced so dragging the duration slider doesn't re-parse the GPX on every
  // pixel. The start offset is pure timeline math and never lands here.
  //
  // No ride, no scene: the wasm engine can synthesize a demo activity, but a
  // stranger's numbers on screen are worse than no preview at all.
  useEffect(() => {
    const ride = pendingRideRef.current ?? rideRef.current
    if (!bootedRef.current || !template || !ride || overlaySeconds == null) return
    const timer = setTimeout(async () => {
      setStatus('Building your overlay…')
      setBusy(true)
      try {
        const out = outputSize(template)
        const retimed = retimeTemplate(baseTemplateRef.current, overlaySeconds)
        const built = initSession(
          modRef.current,
          retimed,
          ride.path,
          out.width,
          out.height,
        )
        rideRef.current = ride
        pendingRideRef.current = null
        setGpxName(ride.name)
        sizeCanvases(built.width, built.height)
        setSession(built)
        setResult(null)
        rewind()
      } catch (e) {
        const message = String(e?.message ?? e)
        // A ride that won't parse is dropped, leaving the last good one (and
        // the wasm session built from it) in place.
        const rejected = pendingRideRef.current
        pendingRideRef.current = null
        setError(rejected ? `Couldn't read ${rejected.name}: ${message}` : message)
      } finally {
        setBusy(false)
      }
    }, 120)
    return () => clearTimeout(timer)
  }, [revision, overlaySeconds])

  // Pull the chosen template's JSON and fonts into the wasm filesystem. Changing
  // template resets the overlay's length to whatever that template wants (or to
  // the clip, when there is one) and rebuilds the scene if a ride is loaded.
  useEffect(() => {
    if (!engineReady || !templateId) return
    const picked = templates.find((t) => t.id === templateId)
    let stale = false

    ;(async () => {
      setStatus('Loading template…')
      setBusy(true)
      try {
        const [templateText, ...fonts] = await Promise.all([
          fetch(picked.template).then((r) => {
            if (!r.ok) throw new Error(`failed to load the ${picked.name} template`)
            return r.text()
          }),
          ...picked.fonts.map((font) =>
            fetch(`/create/fonts/${encodeURIComponent(font)}`).then((r) => {
              if (!r.ok) throw new Error(`failed to load the font ${font}`)
              return r.arrayBuffer()
            }),
          ),
        ])
        if (stale) return

        picked.fonts.forEach((font, i) => {
          writeFile(modRef.current, `/fonts/${font}`, new Uint8Array(fonts[i]))
        })
        baseTemplateRef.current = templateText
        bootedRef.current = true

        setResult(null)
        setStartSeconds(0)
        setOverlaySeconds(
          clipSeconds ? clampOverlay(clipSeconds, clipSeconds) : templateSeconds(templateText),
        )
        setRevision((r) => r + 1)
      } catch (e) {
        if (!stale) setError(String(e?.message ?? e))
      } finally {
        if (!stale) setBusy(false)
      }
    })()

    return () => {
      stale = true
    }
    // clipSeconds is read, not tracked: a new clip retimes the overlay through
    // its own handler, and re-running this on every clip swap would refetch the
    // template for nothing.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [engineReady, templateId, templates])

  // Play the overlay as a loop rather than a scrubber: the timeline is a few
  // seconds long, so a phone-shaped preview is better served by watching it
  // than by dragging it. Frames are picked from wall-clock time, so a slow
  // render drops frames instead of running the loop in slow motion.
  useEffect(() => {
    const state = playRef.current
    if (!playing || !session) return

    let stopped = false
    const tick = () => {
      if (stopped) return
      const { totalFrames, fps } = timelineRef.current
      const elapsed = (performance.now() - state.startedAt) / 1000
      const idx = Math.floor(elapsed * fps) % totalFrames
      if (idx !== state.lastIdx && !state.drawing) {
        if (idx < state.lastIdx) lastOverlayRef.current = -1 // loop wrapped
        state.lastIdx = idx
        state.drawing = true
        drawPreview(idx)
          .catch((e) => setError(String(e?.message ?? e)))
          .finally(() => {
            state.drawing = false
          })
      }
      state.raf = requestAnimationFrame(tick)
    }
    state.raf = requestAnimationFrame(tick)

    return () => {
      stopped = true
      cancelAnimationFrame(state.raf)
    }
  }, [playing, session, startSeconds])

  // With the loop stopped the playhead alone says what's on screen, so a seek, a
  // retime, or a rebuilt session all repaint through here.
  useEffect(() => {
    if (playing || !session) return
    drawPreview(headFrame).catch((e) => setError(String(e?.message ?? e)))
  }, [playing, session, headFrame, startSeconds])

  useEffect(() => {
    ;(async () => {
      try {
        setStatus('Loading templates…')
        const [mod, manifest] = await Promise.all([
          loadEngine(),
          fetch(MANIFEST_URL).then((r) => {
            if (!r.ok) throw new Error('failed to load the template list')
            return r.json()
          }),
        ])
        if (!manifest.length) throw new Error('no templates are available')
        modRef.current = mod
        overlayRef.current = document.createElement('canvas')

        setTemplates(manifest)
        setTemplateId(manifest[0].id) // the template effect takes it from here
        setEngineReady(true)
      } catch (e) {
        setError(String(e?.message ?? e))
        setBusy(false)
      }
    })()
  }, [])

  function togglePlay() {
    if (playing) {
      setHeadFrame(Math.max(playRef.current.lastIdx, 0)) // park on the frame showing
      setPlaying(false)
    } else {
      resume()
    }
  }

  /**
   * The mode picks what Export produces. A still is a frame, so choosing it stops
   * the loop and hands the timeline over to the playhead; going back to video
   * picks the loop up from that same frame.
   */
  function selectMode(next) {
    if (next === mode) return
    setMode(next)
    setResult(null)
    if (next === 'still' && playing) {
      setHeadFrame(Math.max(playRef.current.lastIdx, 0))
      setPlaying(false)
    } else if (next === 'video' && !playing) {
      resume()
    }
  }

  async function onGpxPicked(file) {
    setPanel(null)
    setBusy(true)
    setError(null)
    try {
      setStatus('Reading activity…')
      const bytes = new Uint8Array(await file.arrayBuffer())
      // Keep the loaded ride's file intact until this one has parsed: retiming
      // the overlay reads it again.
      const slot = rideRef.current?.path.startsWith('/ride-a.') ? 'b' : 'a'
      const path = `/ride-${slot}.${rideExtension(file.name, bytes)}`
      writeFile(modRef.current, path, bytes)
      pendingRideRef.current = { path, name: file.name }
      setRevision((r) => r + 1)
    } catch (e) {
      setError(String(e?.message ?? e))
      setBusy(false)
    }
  }

  async function onBackgroundPicked(file) {
    setPanel(null)
    setBusy(true)
    setError(null)
    try {
      setStatus('Reading background…')
      const bg = await loadBackground(file)
      releaseBackground(backgroundRef.current)
      backgroundRef.current = bg
      setBgName(file.name)
      const trimmed = bg.kind === 'video' && bg.fullDuration > bg.duration
      setTrimmedFrom(trimmed ? bg.fullDuration : null)
      setTrimNotice(trimmed)

      if (bg.kind === 'video') {
        // Default: the overlay sweeps the whole ride across the whole clip.
        setClipSeconds(bg.duration)
        setOverlaySeconds(clampOverlay(bg.duration, bg.duration))
        setStartSeconds(0)
      } else {
        setClipSeconds(null)
      }
      setRevision((r) => r + 1)
      // The scene effect clears `busy` once it rebuilds; with no ride yet there
      // is nothing to rebuild, so clear it here or the page stays stuck.
      if (!rideRef.current) setBusy(false)
    } catch (e) {
      setError(String(e?.message ?? e))
      setBusy(false)
    }
  }

  function clearBackground() {
    releaseBackground(backgroundRef.current)
    backgroundRef.current = null
    setBgName(null)
    setPanel(null)
    setTrimNotice(false)
    setTrimmedFrom(null)
    setClipSeconds(null)
    setStartSeconds(0)
    if (baseTemplateRef.current) setOverlaySeconds(templateSeconds(baseTemplateRef.current))
    setRevision((r) => r + 1)
  }

  function save(blob, name) {
    const url = URL.createObjectURL(blob)
    setResult({ url, size: blob.size, name })
    const a = document.createElement('a')
    a.href = url
    a.download = name
    a.click()
  }

  /** A still is one frame, so it needs neither the progress bar nor the cancel path. */
  async function onExportStill() {
    setStatus('Rendering still…')
    setBusy(true)
    setError(null)
    setResult(null)
    try {
      const blob = await exportPng({
        mod: modRef.current,
        timeline,
        background: backgroundRef.current,
        frame: headFrame,
      })
      save(blob, 'cyclemetry.png')
    } catch (e) {
      setError(String(e?.message ?? e))
    } finally {
      setBusy(false)
    }
  }

  async function onExportVideo() {
    cancelRef.current = false
    setPlaying(false) // the encoder needs the wasm session and the canvases
    setProgress(0)
    setError(null)
    setResult(null)
    try {
      const blob = await exportMp4({
        mod: modRef.current,
        timeline,
        background: backgroundRef.current,
        onProgress: setProgress,
        shouldCancel: () => cancelRef.current,
      })
      save(blob, 'cyclemetry.mp4')
    } catch (e) {
      if (!(e instanceof ExportCanceled)) setError(String(e?.message ?? e))
    } finally {
      setProgress(null)
      rewind()
      setPlaying(true)
    }
  }

  /** The dock: open a panel, or close it if it's the open one. */
  function selectPanel(id) {
    // Nothing to manage yet, so skip the panel and go straight to the picker.
    if (id === 'background' && !bgName && !busy) bgOpenRef.current?.()
    else setPanel(panel === id ? null : id)
  }

  /** On phones the activity drawer asks file or Intervals.icu; elsewhere it's a file drop zone. */
  function onStageTap() {
    if (window.matchMedia(PHONE).matches) setPanel('ride')
    else gpxOpenRef.current?.()
  }

  function closePanel(id) {
    setPanel((current) => (current === id ? null : current))
  }

  /**
   * A file dropped anywhere on the desktop editor goes where its kind says:
   * photos and clips become the background, anything else is read as a ride
   * (the parser sniffs GPX, FIT, and TCX from the bytes, so a missing or odd
   * extension still works).
   */
  function routeDrop(file) {
    if (busy || progress !== null) return
    if (/^(image|video)\//.test(file.type)) onBackgroundPicked(file)
    else onGpxPicked(file)
  }

  /**
   * Editor shortcuts, the way a video tool has them: Space plays and pauses,
   * the arrows step a frame (a second with Shift), Home and End jump to the ends.
   * Typing in a field is left alone, and so is Space on a focused button.
   */
  function onKey(e) {
    if (!session || progress !== null || e.metaKey || e.ctrlKey || e.altKey) return
    if (ownsKey(e.target, e.key) || document.querySelector('dialog[open]')) return
    const fps = timelineRef.current?.fps ?? 30
    const step = e.shiftKey ? fps : 1
    if (e.key === ' ') {
      if (mode === 'video') togglePlay()
    } else if (e.key === 'ArrowLeft') seekFrame(currentFrame() - step)
    else if (e.key === 'ArrowRight') seekFrame(currentFrame() + step)
    else if (e.key === 'Home') seekFrame(0)
    else if (e.key === 'End') seekFrame(Infinity)
    else return
    e.preventDefault()
  }

  liveRef.current = { routeDrop, onKey }

  // Bound once on window; they read the latest handlers through liveRef.
  useEffect(() => {
    const hasFiles = (e) => Array.from(e.dataTransfer?.types ?? []).includes('Files')
    const wide = () => window.matchMedia(WIDE).matches

    const onKeyDown = (e) => liveRef.current.onKey(e)
    const onDragEnter = (e) => {
      if (!hasFiles(e) || !wide()) return
      dragDepthRef.current += 1
      setWindowDrag(true)
    }
    const onDragLeave = (e) => {
      if (!hasFiles(e)) return
      dragDepthRef.current = Math.max(dragDepthRef.current - 1, 0)
      if (dragDepthRef.current === 0) setWindowDrag(false)
    }
    // Without this the browser opens a dropped file in place of the editor.
    const onDragOver = (e) => {
      if (hasFiles(e)) e.preventDefault()
    }
    const onDrop = (e) => {
      if (!hasFiles(e)) return
      const handled = e.defaultPrevented // a tile or the stage already took it
      e.preventDefault()
      dragDepthRef.current = 0
      setWindowDrag(false)
      const file = e.dataTransfer.files?.[0]
      if (file && !handled && wide()) liveRef.current.routeDrop(file)
    }

    window.addEventListener('keydown', onKeyDown)
    window.addEventListener('dragenter', onDragEnter)
    window.addEventListener('dragleave', onDragLeave)
    window.addEventListener('dragover', onDragOver)
    window.addEventListener('drop', onDrop)
    return () => {
      window.removeEventListener('keydown', onKeyDown)
      window.removeEventListener('dragenter', onDragEnter)
      window.removeEventListener('dragleave', onDragLeave)
      window.removeEventListener('dragover', onDragOver)
      window.removeEventListener('drop', onDrop)
    }
  }, [])

  const exporting = progress !== null
  const previewAspect = template
    ? `${outputSize(template).width} / ${outputSize(template).height}`
    : '9 / 16'
  const seconds = timeline ? timeline.seconds : 0
  const overlayEnd = (startSeconds ?? 0) + (overlaySeconds ?? 0)
  const domain = clipSeconds ?? MAX_OVERLAY_SECONDS
  domainRef.current = domain
  const headSeconds = timeline ? headFrame / timeline.fps : 0

  // Phones lay these out as one column with a dock; wider screens get the
  // desktop editor (header, activity sidebar, canvas, template and export
  // sidebar). The .canvas and .side wrappers only group on wide screens: on
  // phones they're display: contents, so the phone layout sees the same flat
  // list of children it always has.
  return (
    <div className="create" data-panel={panel ?? undefined}>
      <style>{css}</style>

      <header className="head">
        <a className="head-home" href="/" aria-label="Cyclemetry home">
          <img src="/logo.png" alt="" width="24" height="24" />
          <span className="head-brand wide-only">Cyclemetry</span>
        </a>
        <span className="head-sep wide-only" aria-hidden="true" />
        <h1>Create</h1>
        <span className="head-note wide-only">Runs on your device. Nothing is uploaded.</span>
        <a className="head-app" href="/install/">
          <span className="phone-only">Desktop app</span>
          <span className="wide-only">Get the desktop app</span>
        </a>
      </header>

      <main className="canvas">
        <div className="stage" style={{ '--aspect': previewAspect }}>
          {/* In still mode the playhead is the only thing that moves the frame, so
              the loop stays out of it — otherwise the preview and the frame the
              export takes could drift apart. */}
          <button
            type="button"
            className="preview-hit"
            hidden={!session}
            disabled={!session || exporting || mode === 'still'}
            aria-label={playing ? 'Pause preview' : 'Play preview'}
            onClick={togglePlay}
          >
            <canvas ref={canvasRef} className="preview" style={{ aspectRatio: previewAspect }} />
            {!playing && !exporting && mode === 'video' && (
              <span className="preview-glyph" aria-hidden="true">
                ▶
              </span>
            )}
          </button>

          {/* No ride, nothing on the stage. Showing a stand-in ride here would put
              numbers on screen that aren't the user's — what the template looks
              like is the template cards' job. The canvas stays mounted underneath;
              the refs depend on it. */}
          {!session && (
            <button
              type="button"
              className={`empty${dropping ? ' empty-drag' : ''}`}
              style={{ aspectRatio: previewAspect }}
              disabled={busy}
              onClick={onStageTap}
              onDragOver={(e) => {
                e.preventDefault()
                setDropping(true)
              }}
              onDragLeave={() => setDropping(false)}
              onDrop={(e) => {
                e.preventDefault()
                setDropping(false)
                const dropped = e.dataTransfer.files?.[0]
                if (dropped && !busy) routeDrop(dropped)
              }}
            >
              <span className="empty-glyph" aria-hidden="true">
                ↑
              </span>
              <span className="empty-text">
                {busy ? status : 'Add your activity'}
                {!busy && (
                  <>
                    <span className="empty-sub wide-only">
                      Drop a GPX, FIT, or TCX file anywhere, or click to choose
                    </span>
                    <span className="empty-sub phone-only">
                      From a file or Intervals.icu. It stays on your device.
                    </span>
                  </>
                )}
              </span>
            </button>
          )}
        </div>

        {session && overlaySeconds != null && (
          <div className="timing">
            <div className="transport wide-only">
              <button
                type="button"
                className="transport-play"
                disabled={exporting || mode === 'still'}
                aria-label={playing ? 'Pause' : 'Play'}
                onClick={togglePlay}
              >
                <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden="true">
                  {playing && mode === 'video' ? (
                    <path d="M3 2h3v10H3zM8 2h3v10H8z" fill="currentColor" />
                  ) : (
                    <path d="M3.5 1.8v10.4L12 7z" fill="currentColor" />
                  )}
                </svg>
              </button>
              <span className="transport-clock">
                <span ref={clockRef}>{formatTime(headSeconds)}</span>
                <span className="transport-total"> / {formatTime(seconds)}</span>
              </span>
              <span className="transport-hint">
                {mode === 'still'
                  ? '← → step a frame · Shift for a second'
                  : 'Space to play · ← → step a frame'}
              </span>
            </div>
            <RangeBar
              domain={domain}
              start={startSeconds}
              end={Math.min(overlayEnd, domain)}
              minLength={MIN_OVERLAY_SECONDS}
              maxLength={Math.min(MAX_OVERLAY_SECONDS, domain)}
              lockStart={clipSeconds == null}
              disabled={exporting}
              headRef={headRef}
              onChange={setRange}
              onSeek={seekTo}
            />
            <div className="timing-read">
              <span>{startSeconds.toFixed(1)}s</span>
              {mode === 'still' ? (
                <span className="timing-len">still · {headSeconds.toFixed(1)}s</span>
              ) : (
                <span className="timing-len">overlay · {overlaySeconds.toFixed(1)}s</span>
              )}
              <span>{overlayEnd.toFixed(1)}s</span>
            </div>
          </div>
        )}

        {/* Before a ride loads, the empty stage itself shows what's happening. */}
        {(error || (busy && session)) && (
          <div className="notice">
            <p className={error ? 'msg msg-error' : 'msg'} role={error ? 'alert' : undefined}>
              {error ?? status}
            </p>
            {error && (
              <button
                type="button"
                className="notice-close"
                aria-label="Dismiss"
                onClick={() => setError(null)}
              >
                ✕
              </button>
            )}
          </div>
        )}
        {trimNotice && !error && !busy && (
          <div className="notice phone-only">
            <p className="msg">Using the first {MAX_CLIP_SECONDS} seconds of your clip.</p>
            <button
              type="button"
              className="notice-close"
              aria-label="Dismiss"
              onClick={() => setTrimNotice(false)}
            >
              ✕
            </button>
          </div>
        )}
      </main>

      <aside className="side side-left" aria-label="Activity and background">
        <Sheet
          className="panel-ride"
          title="Add activity"
          label="Activity"
          open={panel === 'ride'}
          onClose={() => closePanel('ride')}
        >
          <RideTile
            file={gpxName}
            onPick={onGpxPicked}
            disabled={busy || exporting}
            openRef={gpxOpenRef}
            sheetOpen={panel === 'ride'}
          />
        </Sheet>

        <Sheet
          className="panel-background"
          title="Background"
          open={panel === 'background'}
          onClose={() => closePanel('background')}
        >
          <UploadTile
            label="Background photo or clip"
            hint={`Optional — clips up to ${MAX_CLIP_SECONDS}s`}
            accept="image/*,video/*"
            file={bgName}
            onPick={onBackgroundPicked}
            onClear={clearBackground}
            disabled={busy || exporting}
            openRef={bgOpenRef}
          />
          {trimmedFrom != null && (
            <p className="msg msg-warn">
              Your clip is {formatClock(trimmedFrom)} long, so this uses the first{' '}
              {MAX_CLIP_SECONDS} seconds. The <a href="/install/">desktop app</a> renders the
              whole thing.
            </p>
          )}
        </Sheet>

        <div className="handoff wide-only">
          <div className="handoff-text">
            <strong>Need more than {MAX_CLIP_SECONDS} seconds?</strong>
            <span>
              The desktop app renders full rides at up to 4K, syncs to your footage
              automatically, and exports ProRes or a transparent overlay.
            </span>
          </div>
          <a className="btn-ghost handoff-cta" href="/install/">
            Get the desktop app
          </a>
        </div>
      </aside>

      <aside className="side side-right" aria-label="Template and export">
        {templates.length > 0 && (
          <Sheet
            className="panel-template"
            title="Template"
            open={panel === 'template'}
            onClose={() => closePanel('template')}
          >
            {templates.map((t) => (
              <button
                key={t.id}
                type="button"
                className={`card${t.id === templateId ? ' card-on' : ''}`}
                aria-pressed={t.id === templateId}
                disabled={busy || exporting}
                onClick={() => {
                  setTemplateId(t.id)
                  setPanel(null)
                }}
              >
                <img className="card-thumb" src={t.preview} alt="" />
                <span className="card-text">
                  <span className="card-name">{t.name}</span>
                  <span className="card-blurb">{t.blurb}</span>
                </span>
              </button>
            ))}
          </Sheet>
        )}

        <div className="panel panel-export">
          <h2 className="side-label wide-only">Export</h2>
          {exporting ? (
            <div className="export">
              <div className="bar">
                <div className="bar-fill" style={{ width: `${Math.round(progress * 100)}%` }} />
              </div>
              <div className="export-row">
                <span className="msg">Encoding… {Math.round(progress * 100)}%</span>
                <button
                  type="button"
                  className="btn-ghost"
                  onClick={() => (cancelRef.current = true)}
                >
                  Cancel
                </button>
              </div>
            </div>
          ) : (
            <div className="export">
              <div className="seg" role="group" aria-label="What to export">
                <button
                  type="button"
                  className={`seg-opt${mode === 'video' ? ' seg-on' : ''}`}
                  aria-pressed={mode === 'video'}
                  disabled={!session || busy}
                  onClick={() => selectMode('video')}
                >
                  Video
                </button>
                <button
                  type="button"
                  className={`seg-opt${mode === 'still' ? ' seg-on' : ''}`}
                  aria-pressed={mode === 'still'}
                  disabled={!session || busy}
                  onClick={() => selectMode('still')}
                >
                  Still
                </button>
              </div>

              <button
                type="button"
                className="btn"
                disabled={!session || busy}
                onClick={mode === 'still' ? onExportStill : onExportVideo}
              >
                {!session
                  ? 'Export'
                  : mode === 'still'
                    ? `Export PNG · ${headSeconds.toFixed(1)}s`
                    : `Export mp4 · ${seconds.toFixed(1)}s`}
              </button>

              {!session && <p className="msg wide-only">Add an activity to export.</p>}
              {session && timeline && (
                <p className="export-meta wide-only">
                  {timeline.width} × {timeline.height} · {timeline.fps} fps ·{' '}
                  {mode === 'still' ? 'PNG' : 'mp4'}
                </p>
              )}
              {session && mode === 'still' && (
                <p className="msg">
                  <span className="phone-only">Drag the playhead to pick the frame.</span>
                  <span className="wide-only">
                    Drag the playhead or use the arrow keys to pick the frame.
                  </span>
                </p>
              )}
            </div>
          )}

          {result && (
            <a className="btn-ghost btn-block" href={result.url} download={result.name}>
              Save again · {formatSize(result.size)}
            </a>
          )}
        </div>
      </aside>

      <Dock
        active={panel}
        onSelect={selectPanel}
        items={[
          { id: 'ride', label: 'Activity', done: gpxName != null, disabled: exporting },
          { id: 'background', label: 'Background', done: bgName != null, disabled: exporting },
          { id: 'template', label: 'Template', disabled: exporting },
          { id: 'export', label: 'Export', primary: true, disabled: !session || exporting },
        ]}
      />

      {windowDrag && (
        <div className="drop-veil wide-only" aria-hidden="true">
          <span>Drop a ride file, or a photo or clip for the background</span>
        </div>
      )}
    </div>
  )
}

const css = `
.create {
  max-width: 480px;
  margin: 0 auto;
  padding: 24px 16px calc(48px + env(safe-area-inset-bottom));
  display: flex;
  flex-direction: column;
  gap: 16px;
}
.head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 12px;
}
.head h1 { font-size: 24px; font-weight: 600; letter-spacing: -0.015em; }
.head-note { font-size: 12px; color: #6F6F6F; }

.stage {
  background:
    radial-gradient(120% 90% at 50% 0%, rgba(220,20,60,0.09), transparent 58%),
    #121212;
  border-radius: 10px;
  padding: 12px;
  display: flex;
  justify-content: center;
}
.preview-hit {
  position: relative;
  display: block;
  width: 100%;
  max-width: 260px;
  padding: 0;
  border: 0;
  background: none;
  border-radius: 6px;
  overflow: hidden;
  cursor: pointer;
  -webkit-tap-highlight-color: transparent;
}
.preview-hit:disabled { cursor: default; }
.preview-hit[hidden] { display: none; }
.preview {
  display: block;
  width: 100%;
  background: #1C1C1C;
}

/* Pre-ride stage: a drop target, not a stand-in ride. */
.empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 12px;
  width: 100%;
  max-width: 260px;
  padding: 16px;
  border: 0;
  border-radius: 6px;
  background: #1C1C1C;
  cursor: pointer;
  transition: background 150ms ease-out;
}
.empty-drag { background: #242424; }
@media (hover: hover) and (pointer: fine) { .empty:hover:not(:disabled) { background: #242424; } }
.empty:disabled { cursor: default; }
.empty-glyph {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 44px;
  height: 44px;
  border-radius: 50%;
  background: #242424;
  color: #A7A7A7;
  font-size: 18px;
}
.empty-drag .empty-glyph { background: #DC143C; color: #FAFAFA; }
.empty-text {
  display: flex;
  flex-direction: column;
  gap: 4px;
  color: #FAFAFA;
  font-size: 14px;
  font-weight: 500;
  text-align: center;
}
.empty-sub { color: #6F6F6F; font-size: 12px; font-weight: 400; }

.card {
  display: flex;
  align-items: center;
  gap: 12px;
  width: 100%;
  padding: 8px 12px 8px 8px;
  border: 0;
  border-radius: 10px;
  background: #1C1C1C;
  text-align: left;
  cursor: pointer;
  transition: background 150ms ease-out, box-shadow 150ms ease-out;
}
@media (hover: hover) and (pointer: fine) { .card:hover:not(:disabled) { background: #242424; } }
.card:disabled { opacity: 0.5; cursor: not-allowed; }
.card-on { background: #242424; box-shadow: inset 0 0 0 1px #DC143C; }
.card-thumb {
  flex: none;
  width: 48px;
  height: 85px; /* 9:16 */
  object-fit: cover;
  border-radius: 6px;
  background: #121212;
}
.card-text { display: flex; flex-direction: column; gap: 3px; min-width: 0; }
.card-name { font-size: 14px; color: #FAFAFA; }
.card-blurb { font-size: 12px; line-height: 1.4; color: #6F6F6F; }
.preview-glyph {
  position: absolute;
  top: 50%;
  left: 50%;
  width: 56px;
  height: 56px;
  transform: translate(-50%, -50%);
  display: flex;
  align-items: center;
  justify-content: center;
  padding-left: 4px; /* optically center the triangle */
  border-radius: 50%;
  background: rgba(0,0,0,0.55);
  backdrop-filter: blur(4px);
  color: #FAFAFA;
  font-size: 22px;
}
.timing {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 16px 16px 14px;
  border-radius: 10px;
  background: #121212;
}

/* One track = the whole clip. The filled window is when the overlay animates;
   the bare track on either side is footage it isn't over (before) or where its
   last frame holds (after). Handles are 44px tall for thumbs, but read as thin. */
.scrub { padding: 26px 0 12px; touch-action: none; }
.scrub-off { opacity: 0.4; pointer-events: none; }
.scrub-track {
  position: relative;
  height: 6px;
  border-radius: 3px;
  background: #242424;
}
/* The scrub band sits above the track so seeking and retiming never contend for
   the same pixels: aim above the line to move the playhead, on it to retime. */
.scrub-seek {
  position: absolute;
  left: 0;
  right: 0;
  top: -26px;
  height: 26px;
  cursor: ew-resize;
  touch-action: none;
}
.scrub-window {
  position: absolute;
  top: 0;
  height: 6px;
  border-radius: 3px;
  background: #DC143C;
  cursor: grab;
}
.scrub-window:active { cursor: grabbing; }
.scrub-grip {
  position: absolute;
  top: 50%;
  width: 20px;
  height: 44px;
  transform: translate(-50%, -50%);
  cursor: ew-resize;
  touch-action: none;
}
/* the visible pill inside the oversized hit target */
.scrub-grip::after {
  content: '';
  position: absolute;
  top: 50%;
  left: 50%;
  width: 10px;
  height: 24px;
  transform: translate(-50%, -50%);
  border-radius: 5px;
  background: #FAFAFA;
  box-shadow: 0 1px 4px rgba(0,0,0,0.5);
  transition: transform 120ms ease-out;
}
.scrub-grip.scrub-live::after { transform: translate(-50%, -50%) scale(1.12); }
.scrub-head {
  position: absolute;
  top: -18px;
  left: 0;
  width: 2px;
  height: 24px;
  border-radius: 1px;
  background: #FAFAFA;
  opacity: 0.9;
  pointer-events: none;
}
/* the cap reads as the thing you grab; the hit target is the band behind it */
.scrub-head::after {
  content: '';
  position: absolute;
  top: -2px;
  left: 50%;
  width: 10px;
  height: 10px;
  transform: translateX(-50%);
  border-radius: 50%;
  background: #FAFAFA;
  box-shadow: 0 1px 4px rgba(0,0,0,0.5);
}
.timing-read {
  display: flex;
  justify-content: space-between;
  font-size: 12px;
  color: #6F6F6F;
  font-variant-numeric: tabular-nums;
}
.timing-len { color: #A7A7A7; }

.msg { font-size: 13px; line-height: 1.5; color: #6F6F6F; }
.msg-error { color: #EF4444; overflow-wrap: anywhere; }
.msg-warn { color: #A7A7A7; }
.msg a, .handoff a:not(.btn-ghost) { color: #FAFAFA; text-decoration: underline; text-underline-offset: 2px; cursor: pointer; }

/* The way out to the desktop app for anything past the browser's limits. */
.handoff {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin-top: 8px;
  padding: 12px 12px 12px 16px;
  border-radius: 10px;
  background: #121212;
}
.handoff-text { display: flex; flex-direction: column; gap: 2px; font-size: 13px; line-height: 1.45; color: #6F6F6F; }
.handoff-text strong { color: #FAFAFA; font-weight: 500; }
.handoff-cta { flex-shrink: 0; text-decoration: none; }
@media (max-width: 420px) {
  .handoff { flex-direction: column; align-items: stretch; }
  .handoff-cta { text-align: center; }
}

.tile { background: #1C1C1C; border-radius: 10px; transition: background 150ms ease-out; }
.tile-drag { background: #242424; }
.tile-off { opacity: 0.5; }
.tile-hit {
  display: flex;
  align-items: center;
  gap: 12px;
  width: 100%;
  min-height: 56px;
  padding: 12px 12px 12px 16px;
  background: none;
  border: 0;
  text-align: left;
  cursor: pointer;
}
.tile-off .tile-hit { cursor: not-allowed; }
.tile-text { flex: 1; display: flex; flex-direction: column; gap: 2px; min-width: 0; }
.tile-label {
  font-size: 14px;
  color: #FAFAFA;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.tile-hint { font-size: 12px; color: #6F6F6F; }
.tile-cta {
  flex: none;
  padding: 8px 12px;
  border-radius: 8px;
  background: #242424;
  color: #FAFAFA;
  font-size: 13px;
  font-weight: 500;
}
.tile-clear {
  display: block;
  width: 100%;
  padding: 10px 16px;
  border: 0;
  border-top: 1px solid rgba(255,255,255,0.06);
  border-radius: 0 0 10px 10px;
  background: none;
  color: #6F6F6F;
  font-size: 13px;
  text-align: left;
  cursor: pointer;
}
@media (hover: hover) and (pointer: fine) { .tile-clear:hover { color: #A7A7A7; } }

/* The ride tile's panels: where from, then Intervals.icu's key form and rides. */
.icu-body { display: flex; flex-direction: column; gap: 10px; padding: 4px 16px 16px; }
.icu-row { display: flex; gap: 8px; }
.icu-input {
  flex: 1;
  min-width: 0;
  height: 40px;
  padding: 0 12px;
  border: 0;
  border-radius: 6px;
  background: #242424;
  color: #FAFAFA;
  font-size: 16px; /* under 16px, iOS zooms the page on focus */
  outline: none;
}
.icu-input::placeholder { color: #A7A7A7; }
.icu-input:focus { box-shadow: 0 0 0 1px #A7A7A7; }
.icu-connect { background: #242424; color: #FAFAFA; }
.icu-connect:disabled { color: #6F6F6F; cursor: not-allowed; }
.icu-list {
  max-height: 320px;
  overflow-y: auto;
  border-top: 1px solid rgba(255,255,255,0.06);
}
.icu-ride {
  display: flex;
  flex-direction: column;
  gap: 2px;
  width: 100%;
  padding: 10px 16px;
  border: 0;
  background: none;
  text-align: left;
  cursor: pointer;
  transition: background 150ms ease-out;
}
@media (hover: hover) and (pointer: fine) { .icu-ride:hover:not(:disabled) { background: #242424; } }
.icu-ride:disabled { cursor: not-allowed; opacity: 0.5; }
.icu-ride .tile-label { max-width: 100%; }
.icu-note { padding: 12px 16px; }
.icu-foot {
  display: flex;
  justify-content: space-between;
  border-top: 1px solid rgba(255,255,255,0.06);
}
.icu-link {
  padding: 12px 16px;
  border: 0;
  background: none;
  color: #A7A7A7;
  font-size: 13px;
  cursor: pointer;
}
@media (hover: hover) and (pointer: fine) { .icu-link:hover:not(:disabled) { color: #FAFAFA; } }
.icu-link:disabled { cursor: not-allowed; opacity: 0.5; }
.icu-disconnect { margin-left: auto; }

.btn {
  min-height: 52px;
  border: 0;
  border-radius: 10px;
  background: #DC143C;
  box-shadow: 0 0 24px rgba(220,20,60,0.25);
  color: #FAFAFA;
  font-size: 15px;
  font-weight: 600;
  cursor: pointer;
  transition: background 150ms ease-out;
}
@media (hover: hover) and (pointer: fine) { .btn:hover:not(:disabled) { background: #F04060; } }
.btn:disabled { background: #242424; box-shadow: none; color: #6F6F6F; cursor: not-allowed; }

.btn-ghost {
  padding: 10px 16px;
  border: 0;
  border-radius: 8px;
  background: #1C1C1C;
  color: #A7A7A7;
  font-size: 13px;
  cursor: pointer;
}
@media (hover: hover) and (pointer: fine) { .btn-ghost:hover { background: #242424; color: #FAFAFA; } }
.btn-block { display: block; min-height: 44px; line-height: 24px; text-align: center; }

/* Mode picker stays neutral — crimson is reserved for the CTA underneath it. */
.seg {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 2px;
  padding: 2px;
  border-radius: 10px;
  background: #1C1C1C;
}
.seg-opt {
  min-height: 36px;
  border: 0;
  border-radius: 8px;
  background: none;
  color: #6F6F6F;
  font-size: 13px;
  font-weight: 500;
  cursor: pointer;
  transition: background 150ms ease-out, color 150ms ease-out;
}
@media (hover: hover) and (pointer: fine) { .seg-opt:hover:not(:disabled):not(.seg-on) { color: #A7A7A7; } }
.seg-opt:disabled { cursor: not-allowed; }
.seg-on { background: #242424; color: #FAFAFA; }

.export { display: flex; flex-direction: column; gap: 8px; }
.bar { height: 6px; border-radius: 3px; background: #242424; overflow: hidden; }
.bar-fill { height: 100%; background: #DC143C; transition: width 150ms ease-out; }
.export-row { display: flex; align-items: center; justify-content: space-between; gap: 12px; }

.create button { touch-action: manipulation; -webkit-user-select: none; user-select: none; -webkit-touch-callout: none; }
.create button, .create a { -webkit-tap-highlight-color: transparent; }
.sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }

/* Wide screens: every panel sits on the page, so the wrappers only group. The
   drawers are <dialog>s, so undo the browser's dialog box. */
.panel-sheet {
  position: static;
  width: auto;
  height: auto;
  max-width: none;
  max-height: none;
  margin: 0;
  padding: 0;
  border: 0;
  background: none;
  color: inherit;
}
.sheet { display: contents; }
.panel { display: flex; flex-direction: column; gap: 8px; }
.panel-export:empty { display: none; }
.phone-only, .dock, .sheet-scrim, .sources-closed { display: none; }

/* Phones: an app screen instead of a page. The site nav goes, the preview takes
   whatever height is left, and the dock opens one tool at a time. Pickers slide
   up in a drawer; Export pushes the preview up instead of covering it, since
   choosing a still needs both the frame and the timeline in view. */
@media ${PHONE} {
  html, body { overscroll-behavior: none; }
  .nextra-navbar, .nextra-mobile-nav { display: none !important; }
  .wide-only { display: none !important; }
  .phone-only { display: revert; }

  .create {
    max-width: none;
    height: 100vh;
    height: 100dvh;
    padding: env(safe-area-inset-top, 0px) 0 0;
    gap: 8px;
    overflow: hidden;
  }
  .create button:active:not(:disabled) { opacity: 0.7; }
  .canvas, .side { display: contents; } /* wide-screen groupings only */

  .head { flex: none; align-items: center; min-height: 48px; padding: 0 8px 0 16px; }
  .head h1 { flex: 1; font-size: 16px; letter-spacing: -0.01em; }
  .head-home, .head-app { display: flex; align-items: center; min-height: 44px; }
  .head-app { padding: 0 8px; color: #A7A7A7; font-size: 13px; text-decoration: none; }

  .stage {
    flex: 1;
    min-height: 0;
    margin: 0 8px;
    align-items: center;
    background: #121212;
    container-type: size;
  }
  /* Fit the frame inside the stage whichever way it's short. */
  .preview-hit, .empty { width: min(100cqw, calc(100cqh * var(--aspect))); max-width: none; }

  .timing { flex: none; order: 1; margin: 0 8px; }

  .panel-export { display: none; flex: none; order: 2; margin: 0 8px; }
  .create[data-panel='export'] .panel-export { display: flex; }
  .panel-export .msg { padding: 0 8px; }

  .panel-sheet:not([open]) { display: none; }
  .panel-sheet[open] {
    position: fixed;
    inset: 0;
    width: 100%;
    height: 100dvh;
    margin: 0;
    gap: 0;
    justify-content: flex-end;
    overflow: hidden;
  }
  .panel-sheet::backdrop { background: none; } /* .sheet-scrim fades with the drag */
  .sheet-scrim { display: block; position: absolute; inset: 0; background: rgba(0,0,0,0.6); }
  .sheet {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 0 12px calc(16px + env(safe-area-inset-bottom, 0px));
    border-radius: 14px 14px 0 0;
    background: #121212;
    outline: none;
    touch-action: none; /* the drag owns every axis, outside .sheet-scroll */
    will-change: transform;
  }
  /* More sheet below the fold, so pulling up never shows a gap. */
  .sheet::after {
    content: '';
    position: absolute;
    top: 100%;
    left: 0;
    right: 0;
    height: 50vh;
    background: #121212;
  }
  .sheet-head { position: relative; display: flex; align-items: center; min-height: 60px; padding: 12px 0 0 4px; }
  .sheet-handle {
    position: absolute;
    top: 8px;
    left: 50%;
    width: 36px;
    height: 4px;
    margin-left: -18px;
    border-radius: 2px;
    background: #6F6F6F;
  }
  .sheet-title { flex: 1; color: #FAFAFA; font-size: 16px; font-weight: 600; }
  .sheet-close {
    width: 44px;
    height: 44px;
    margin-right: -8px;
    border: 0;
    background: none;
    color: #A7A7A7;
    font-size: 14px;
    cursor: pointer;
  }
  .sheet .msg { padding: 0 4px; }
  .sheet .icu-body .msg { padding: 0; }
  .sheet .icu-note { padding: 12px 16px; }

  .panel-ride .tile { overflow: hidden; }
  .panel-ride .tile-hit { display: none; }
  .panel-ride .icu-list { border-top: 0; }
  .sheet-back {
    display: block;
    min-height: 44px;
    padding: 0 16px;
    border: 0;
    background: none;
    color: #A7A7A7;
    font-size: 14px;
    cursor: pointer;
  }
  .icu-ride { min-height: 60px; justify-content: center; }
  .sheet-scroll { max-height: 50dvh; overscroll-behavior: contain; touch-action: pan-y; }
  .sources-closed { display: block; }
  .source { position: relative; min-height: 68px; padding-right: 40px; }
  .source + .source { border-top: 1px solid rgba(255,255,255,0.06); }
  .source::after { content: '›'; position: absolute; right: 16px; top: 50%; color: #6F6F6F; font-size: 20px; line-height: 0; }

  .notice {
    position: fixed;
    z-index: 10;
    top: calc(env(safe-area-inset-top, 0px) + 56px);
    left: 16px;
    right: 16px;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
    width: fit-content;
    margin: 0 auto;
    padding: 4px 16px;
    border-radius: 10px;
    background: #242424;
    box-shadow: 0 4px 16px rgba(0,0,0,0.5);
  }
  .notice .msg { padding: 4px 0; color: #A7A7A7; }
  .notice .msg-error { color: #EF4444; }
  .notice-close {
    flex: none;
    width: 44px;
    height: 44px;
    margin-right: -12px;
    border: 0;
    background: none;
    color: #A7A7A7;
    font-size: 14px;
    cursor: pointer;
  }

  .dock {
    flex: none;
    order: 3;
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: 1fr;
    padding: 6px 8px calc(6px + env(safe-area-inset-bottom, 0px));
    background: #121212;
    border-top: 1px solid rgba(255,255,255,0.06);
  }
  .dock-item {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    min-height: 52px;
    padding: 2px 0;
    border: 0;
    background: none;
    color: #A7A7A7;
    font-size: 11px;
    font-weight: 500;
    cursor: pointer;
  }
  .dock-icon {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 56px;
    height: 32px;
    border-radius: 10px;
    transition: background 150ms ease-out;
  }
  .dock-on { color: #FAFAFA; }
  .dock-on .dock-icon { background: #242424; }
  .dock-item:disabled { color: #6F6F6F; cursor: not-allowed; }
  /* Export lights up once there's something to export. */
  .dock-primary:not(:disabled):not(.dock-on) { color: #FAFAFA; }
  .dock-primary:not(:disabled):not(.dock-on) .dock-icon { background: #DC143C; }
  .dock-dot {
    position: absolute;
    top: 4px;
    right: 12px;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: #22C55E;
  }
}

/* Desktop and tablet: the editor takes the window, laid out like the desktop
   app. Solid black frame, 8px gaps, one #121212 panel per zone: a header, the
   activity and background on the left, the canvas with its transport and
   timeline in the middle, templates and export on the right. The site nav and
   footer step aside; the header links back to them. */
@media ${WIDE} {
  html:has(.create), body:has(.create) { overflow: hidden; }
  body:has(.create) .nextra-navbar,
  body:has(.create) footer { display: none !important; }

  .create {
    position: fixed;
    inset: 0;
    z-index: 40;
    max-width: none;
    margin: 0;
    padding: 8px;
    display: grid;
    grid-template-columns: 284px minmax(0, 1fr) 292px;
    grid-template-rows: 52px minmax(0, 1fr);
    grid-template-areas:
      "head head head"
      "left canvas right";
    gap: 8px;
    background: #000;
    color: #FAFAFA;
  }

  /* Header */
  .head {
    grid-area: head;
    align-items: center;
    justify-content: flex-start;
    gap: 12px;
    padding: 0 8px 0 14px;
    border-radius: 10px;
    background: #121212;
  }
  .head-home {
    display: flex;
    align-items: center;
    gap: 8px;
    color: #FAFAFA;
    font-size: 14px;
    font-weight: 600;
    letter-spacing: -0.01em;
    text-decoration: none;
  }
  .head-home img { border-radius: 6px; }
  .head-sep { width: 1px; height: 20px; background: rgba(255,255,255,0.07); }
  .head h1 { font-size: 14px; font-weight: 500; letter-spacing: 0; color: #A7A7A7; }
  .head-note { margin-left: auto; font-size: 12px; color: #6F6F6F; }
  .head-app {
    display: flex;
    align-items: center;
    height: 34px;
    padding: 0 14px;
    border-radius: 8px;
    background: #1C1C1C;
    color: #FAFAFA;
    font-size: 13px;
    font-weight: 500;
    text-decoration: none;
    transition: background 150ms ease-out;
  }
  @media (hover: hover) and (pointer: fine) { .head-app:hover { background: #242424; } }

  /* Sidebars */
  .side {
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 20px;
    padding: 14px 12px 12px;
    border-radius: 10px;
    background: #121212;
    overflow-y: auto;
    scrollbar-width: thin;
    scrollbar-color: #242424 transparent;
  }
  .side-left { grid-area: left; }
  .side-right { grid-area: right; overflow: hidden; }
  .side-label {
    margin: 0 0 0 4px;
    font-size: 13px;
    font-weight: 500;
    letter-spacing: 0.01em;
    color: #A7A7A7;
  }
  .side .panel { gap: 8px; }

  /* Templates scroll; Export stays pinned to the bottom of the panel. */
  .panel-template {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    margin: -2px -4px 0;
    padding: 2px 4px 4px;
    scrollbar-width: thin;
    scrollbar-color: #242424 transparent;
  }
  .panel-template .side-label { position: sticky; top: -2px; z-index: 1; margin: 0; padding: 2px 0 6px 4px; background: #121212; }
  .panel-export {
    flex: none;
    margin: 0 -12px -12px;
    padding: 14px 12px 12px;
    border-top: 1px solid rgba(255,255,255,0.06);
  }
  .export-meta {
    font-family: var(--font-mono);
    font-size: 11px;
    color: #6F6F6F;
    font-variant-numeric: tabular-nums;
    text-align: center;
  }
  .panel-export .msg { text-align: center; }
  .btn { min-height: 44px; }

  .handoff {
    flex-direction: column;
    align-items: stretch;
    gap: 12px;
    margin-top: auto;
    padding: 14px;
    background: #1C1C1C;
  }
  .handoff-cta { text-align: center; background: #242424; color: #FAFAFA; }
  @media (hover: hover) and (pointer: fine) { .handoff-cta:hover { background: #2E2E2E; } }

  /* Canvas: the preview fills whatever the window gives it, the transport and
     timeline sit under it in the same panel. */
  .canvas {
    grid-area: canvas;
    position: relative;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    border-radius: 10px;
    background: #121212;
    overflow: hidden;
  }
  .stage {
    flex: 1;
    min-height: 0;
    align-items: center;
    padding: 24px;
    border-radius: 0;
    background: none;
    container-type: size;
  }
  .preview-hit, .empty { width: min(100cqw, calc(100cqh * var(--aspect))); max-width: none; }
  .preview-hit { border-radius: 8px; box-shadow: 0 8px 40px rgba(0,0,0,0.5); }
  .empty { gap: 16px; border-radius: 8px; }
  .empty-glyph { width: 52px; height: 52px; font-size: 20px; }
  .empty-text { font-size: 15px; }
  .empty-sub { max-width: 220px; margin: 0 auto; font-size: 13px; line-height: 1.45; }

  .timing {
    flex: none;
    gap: 6px;
    padding: 10px 20px 14px;
    border-top: 1px solid rgba(255,255,255,0.06);
    border-radius: 0;
    background: none;
  }
  .transport { display: flex; align-items: center; gap: 12px; }
  .transport-play {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 32px;
    height: 32px;
    border: 0;
    border-radius: 8px;
    background: #1C1C1C;
    color: #FAFAFA;
    cursor: pointer;
    transition: background 150ms ease-out;
  }
  @media (hover: hover) and (pointer: fine) { .transport-play:hover:not(:disabled) { background: #242424; } }
  .transport-play:disabled { color: #6F6F6F; cursor: not-allowed; }
  .transport-clock {
    font-family: var(--font-mono);
    font-size: 13px;
    font-weight: 500;
    color: #FAFAFA;
    font-variant-numeric: tabular-nums;
  }
  .transport-total { color: #6F6F6F; font-weight: 400; }
  .transport-hint { margin-left: auto; font-size: 12px; color: #6F6F6F; }
  /* A mouse aims finer than a thumb, so the track can sit tighter. */
  .scrub { padding: 22px 0 8px; }
  .scrub-seek { top: -22px; height: 22px; }
  .timing-read { font-family: var(--font-mono); font-size: 11px; }

  /* Status and errors float over the top of the canvas. */
  .notice {
    position: absolute;
    z-index: 2;
    top: 16px;
    left: 50%;
    transform: translateX(-50%);
    display: flex;
    align-items: center;
    gap: 4px;
    max-width: calc(100% - 32px);
    padding: 4px 6px 4px 14px;
    border-radius: 10px;
    background: #242424;
    box-shadow: 0 4px 16px rgba(0,0,0,0.5);
  }
  .notice .msg { padding: 4px 8px 4px 0; color: #A7A7A7; }
  .notice .msg-error { color: #EF4444; }
  .notice-close {
    flex: none;
    width: 28px;
    height: 28px;
    border: 0;
    border-radius: 6px;
    background: none;
    color: #A7A7A7;
    font-size: 12px;
    cursor: pointer;
  }
  @media (hover: hover) and (pointer: fine) { .notice-close:hover { background: #2E2E2E; color: #FAFAFA; } }

  /* A file over the window: say where it'll go. The veil never takes the drop;
     whatever is under the pointer does, and the window catches the rest. */
  .drop-veil {
    position: fixed;
    inset: 8px;
    z-index: 50;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: 10px;
    background: rgba(0,0,0,0.55);
    box-shadow: inset 0 0 0 2px #DC143C;
    pointer-events: none;
  }
  .drop-veil span {
    padding: 12px 18px;
    border-radius: 10px;
    background: #242424;
    color: #FAFAFA;
    font-size: 14px;
    font-weight: 500;
  }
}

/* Narrower desktops and tablets: no room for two sidebars, so templates and
   export move under the activity column and the canvas keeps its width. */
@media (min-width: 768px) and (max-width: 1119px) {
  .create {
    grid-template-columns: 300px minmax(0, 1fr);
    grid-template-rows: 52px auto minmax(0, 1fr);
    grid-template-areas:
      "head head"
      "left canvas"
      "right canvas";
  }
  .side-left { overflow: visible; }
  .handoff { display: none; }
  .head-note { display: none; }
  .head-app { margin-left: auto; }
}
`
