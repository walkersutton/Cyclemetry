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
import { exportVideo, ExportCanceled, VIDEO_FORMATS } from './lib/exportVideo'
import { exportStill, STILL_FORMATS } from './lib/exportStill'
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
// the background clip is decoded and the finished video encoded with WebCodecs.
// Nothing leaves the device.
//
// Nothing is rendered until a ride is loaded: before that the page is a template
// picker, and the stage shows the chosen template's preview rather than a demo
// ride that isn't the user's.

const MANIFEST_URL = '/create/manifest.json'

/**
 * Output widths on offer. Templates are authored at 4K and scale down to these.
 * 4K itself stays with the desktop app: in wasm it's too slow to be worth it.
 */
const OUTPUT_WIDTHS = [720, 1080, 1440]
const OUTPUT_FPS = [24, 25, 30, 50, 60]

/** The preview always renders at this, whatever the export is set to. */
const PREVIEW_WIDTH = 1080

function outputSize({ width, height }, outWidth = PREVIEW_WIDTH) {
  const scale = outWidth / width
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

/** Let React paint first: rebuilding the scene blocks the page for a moment. */
function nextPaint() {
  return new Promise((resolve) => setTimeout(resolve, 50))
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
 * How far off the playhead's centre a press landed, when it landed close enough
 * to mean "grab this". Keeping that distance stops the playhead jumping to the
 * finger; anywhere else on the bar the answer is 0 and it goes where you pressed.
 */
function grabOffset(e, head) {
  const rect = head.getBoundingClientRect()
  const dx = e.clientX - (rect.left + rect.width / 2)
  return Math.abs(dx) <= (e.pointerType === 'touch' ? 22 : 8) ? dx : 0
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
    if (disabled || dragRef.current) return // a second finger can't take over
    e.preventDefault()
    e.currentTarget.setPointerCapture(e.pointerId)
    const anchor = handle === 'end' ? end : start
    dragRef.current = { id: e.pointerId, handle, grab: timeAt(e.clientX) - anchor }
    setGrabbed(handle)
  }

  // Emits (start, length) rather than two endpoints: sliding the window reuses
  // the current length untouched, so a pure slide can't drift the overlay's
  // duration by a rounding step and force a wasm rebuild.
  function move(e) {
    const drag = dragRef.current
    if (drag?.id !== e.pointerId) return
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

  function release(e) {
    if (dragRef.current?.id !== e.pointerId) return
    dragRef.current = null
    setGrabbed(null)
  }

  const grip = (handle) => ({
    onPointerDown: (e) => begin(e, handle),
    onPointerMove: move,
    onPointerUp: release,
    onPointerCancel: release,
  })

  // The scrub strip jumps to wherever it's pressed, unless that's the playhead
  // itself, then tracks the pointer.
  const seekBand = {
    onPointerDown: (e) => {
      if (disabled || dragRef.current) return
      e.preventDefault()
      e.currentTarget.setPointerCapture(e.pointerId)
      const offset = grabOffset(e, headRef.current)
      dragRef.current = { id: e.pointerId, offset }
      setGrabbed('seek')
      onSeek(timeAt(e.clientX - offset))
    },
    onPointerMove: (e) => {
      const drag = dragRef.current
      if (drag?.id === e.pointerId) onSeek(timeAt(e.clientX - drag.offset))
    },
    onPointerUp: release,
    onPointerCancel: release,
  }

  return (
    <div className={`scrub${disabled ? ' scrub-off' : ''}`}>
      <div ref={trackRef} className="scrub-track">
        <div className="scrub-seek" {...seekBand} />
        <span
          ref={headRef}
          className={`scrub-head${grabbed === 'seek' ? ' scrub-live' : ''}`}
          aria-hidden="true"
        />
        <div
          className={`scrub-window${grabbed === 'window' ? ' scrub-live' : ''}`}
          style={{ left: pct(start), width: pct(end - start) }}
          {...grip('window')}
        />
        <div
          className={`scrub-grip${grabbed === 'start' ? ' scrub-live' : ''}`}
          style={{ left: pct(start) }}
          role="slider"
          aria-label="Overlay start"
          aria-valuenow={Number(start.toFixed(1))}
          {...grip('start')}
        />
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

/**
 * The timeline when there's no clip: the export is the overlay and nothing else,
 * so the bar only plays and scrubs. How long it runs is set by LengthField.
 */
function SeekBar({ domain, value, disabled, headRef, onSeek }) {
  const trackRef = useRef(null)
  const dragRef = useRef(null) // { id, offset } of the finger holding the playhead
  const [held, setHeld] = useState(false)

  function seek(e) {
    const rect = trackRef.current.getBoundingClientRect()
    const t = ((e.clientX - dragRef.current.offset - rect.left) / rect.width) * domain
    onSeek(Math.min(Math.max(t, 0), domain))
  }

  function release(e) {
    if (dragRef.current?.id !== e.pointerId) return
    dragRef.current = null
    setHeld(false)
  }

  return (
    <div
      className={`scrub scrub-plain${disabled ? ' scrub-off' : ''}`}
      role="slider"
      aria-label="Playhead"
      aria-valuemin={0}
      aria-valuemax={Number(domain.toFixed(1))}
      aria-valuenow={Number(value.toFixed(1))}
      onPointerDown={(e) => {
        if (disabled || dragRef.current) return
        e.preventDefault()
        e.currentTarget.setPointerCapture(e.pointerId)
        dragRef.current = { id: e.pointerId, offset: grabOffset(e, headRef.current) }
        setHeld(true)
        seek(e)
      }}
      onPointerMove={(e) => dragRef.current?.id === e.pointerId && seek(e)}
      onPointerUp={release}
      onPointerCancel={release}
    >
      <div ref={trackRef} className="scrub-track">
        <div className="scrub-fill" />
        <span
          ref={headRef}
          className={`scrub-head${held ? ' scrub-live' : ''}`}
          aria-hidden="true"
        />
      </div>
    </div>
  )
}

/** One of the export's settings: a native select, so phones get their own picker. */
function OutputSelect({ label, value, options, onChange }) {
  return (
    <span className="out">
      <span className="out-label phone-only" aria-hidden="true">
        {label}
      </span>
      <select
        className="out-select"
        aria-label={label}
        value={value}
        onChange={(e) => onChange(e.target.value)}
      >
        {options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
      <svg className="out-caret" viewBox="0 0 10 10" width="10" height="10" aria-hidden="true">
        <path d="m2 3.5 3 3 3-3" />
      </svg>
    </span>
  )
}

/**
 * The "i" beside the format menu: what each format is good for. Opens on hover
 * with a mouse, or on a tap or key press; Esc or a tap elsewhere closes it. A
 * native popover, so the side panel can't clip it.
 */
function FormatInfo({ formats }) {
  const buttonRef = useRef(null)
  const notesRef = useRef(null)

  function place(e) {
    if (e.newState !== 'open') return
    const options = buttonRef.current.closest('.export').getBoundingClientRect()
    const button = buttonRef.current.getBoundingClientRect()
    const page = document.documentElement
    notesRef.current.style.right = `${page.clientWidth - options.right}px`
    notesRef.current.style.bottom = `${page.clientHeight - button.top + 8}px`
  }

  return (
    <>
      <button
        ref={buttonRef}
        type="button"
        className="out-info"
        aria-label="About these formats"
        popoverTarget="format-notes"
        popoverTargetAction="show"
        onPointerEnter={(e) => e.pointerType === 'mouse' && notesRef.current.showPopover()}
        onPointerLeave={(e) => e.pointerType === 'mouse' && notesRef.current.hidePopover()}
      >
        <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
          <circle cx="8" cy="8" r="6.5" />
          <path d="M8 7.5v3.5M8 5v.01" />
        </svg>
      </button>
      <div ref={notesRef} id="format-notes" className="out-notes" popover="auto" onBeforeToggle={place}>
        <dl>
          {Object.entries(formats).map(([id, { label, hint }]) => (
            <div key={id}>
              <dt>{label}</dt>
              <dd>{hint}</dd>
            </div>
          ))}
        </dl>
      </div>
    </>
  )
}

/** How long the export runs, in seconds: step it, or type a number. */
function LengthField({ value, onChange, disabled }) {
  const [draft, setDraft] = useState(null) // what's being typed; null when not editing

  function commit() {
    const typed = Number.parseFloat(draft)
    setDraft(null)
    if (!Number.isFinite(typed)) return
    const next = clampOverlay(Math.round(typed * 10) / 10)
    if (next !== value) onChange(next)
  }

  /** One whole second up or down, from whatever the field shows. */
  function step(by) {
    const typed = Number.parseFloat(draft)
    const from = Number.isFinite(typed) ? clampOverlay(typed) : value
    setDraft(null)
    onChange(clampOverlay(by < 0 ? Math.ceil(from) - 1 : Math.floor(from) + 1))
  }

  const text = draft ?? String(Number(value.toFixed(1)))

  return (
    <div className="len">
      <label className="len-label" htmlFor="export-length">
        Length
      </label>
      <div className="len-field">
        <button
          type="button"
          className="len-step"
          aria-label="One second shorter"
          disabled={disabled || value <= MIN_OVERLAY_SECONDS}
          onClick={() => step(-1)}
        >
          −
        </button>
        <span className="len-value">
          <input
            id="export-length"
            className="len-input"
            type="text"
            inputMode="decimal"
            autoComplete="off"
            disabled={disabled}
            value={text}
            style={{ '--chars': Math.max(text.length, 1) }}
            onFocus={(e) => e.target.select()}
            onChange={(e) => setDraft(e.target.value)}
            onBlur={() => draft != null && commit()}
            onKeyDown={(e) => {
              if (e.key === 'Enter') e.currentTarget.blur()
            }}
          />
          <span>sec</span>
        </span>
        <button
          type="button"
          className="len-step"
          aria-label="One second longer"
          disabled={disabled || value >= MAX_OVERLAY_SECONDS}
          onClick={() => step(1)}
        >
          +
        </button>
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
  const lengthRef = useRef(null) // a length the user set; it outlives template changes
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
  const [outWidth, setOutWidth] = useState(PREVIEW_WIDTH)
  const [outFps, setOutFps] = useState(30)
  const [videoFormat, setVideoFormat] = useState('mp4')
  const [stillFormat, setStillFormat] = useState('png')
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
      // On the track, so the plain scrubber's fill can follow it too.
      headRef.current.parentElement.style.setProperty(
        '--head',
        `${Math.min((i / tl.fps / domainRef.current) * 100, 100)}%`,
      )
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

  /** No clip: the overlay is the whole export, so its length is the export's. */
  function setLength(length) {
    lengthRef.current = length
    setResult(null)
    setRange(0, length)
  }

  /** With a clip loaded, both ends of the overlay window come from the scrub bar. */
  function setRange(start, length) {
    setStartSeconds(start)
    setOverlaySeconds(length)
    rewind()
  }

  /** Build the wasm scene; with no size or rate given, the preview's. */
  function buildScene(ride, { width, fps } = {}) {
    const out = outputSize(template, width)
    const text = retimeTemplate(baseTemplateRef.current, overlaySeconds, fps)
    return initSession(modRef.current, text, ride.path, out.width, out.height)
  }

  /**
   * Run an export at the chosen size and rate. The engine holds one scene at a
   * time, so when those differ from the preview's, the preview's scene is swapped
   * out for the export and put back after.
   */
  async function withOutputScene({ fps }, run) {
    if (outWidth === session.width && fps === session.fps) return run(timeline)
    try {
      const built = buildScene(rideRef.current, { width: outWidth, fps })
      return await run(buildTimeline(built, clipSeconds, startSeconds))
    } finally {
      buildScene(rideRef.current)
      lastOverlayRef.current = -1
    }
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
        const built = buildScene(ride)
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
  // template resets the overlay's length to the clip when there is one, else to
  // what the user set, else to whatever that template wants, and rebuilds the
  // scene if a ride is loaded.
  useEffect(() => {
    if (!engineReady || !templateId) return
    const picked = templates.find((t) => t.id === templateId)
    let stale = false

    ;(async () => {
      // The first template is part of starting up, so the label holds steady.
      if (bootedRef.current) setStatus('Loading template…')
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
          clipSeconds
            ? clampOverlay(clipSeconds, clipSeconds)
            : (lengthRef.current ?? templateSeconds(templateText)),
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
        // The home page links here with a template already chosen.
        const asked = new URLSearchParams(window.location.search).get('template')
        const first = manifest.find((t) => t.id === asked) ?? manifest[0]
        setTemplateId(first.id) // the template effect takes it from here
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
    if (baseTemplateRef.current) {
      setOverlaySeconds(lengthRef.current ?? templateSeconds(baseTemplateRef.current))
    }
    setRevision((r) => r + 1)
  }

  /** A changed setting outdates the last export, so its Save again goes. */
  function changeOutput(set, value) {
    set(value)
    setResult(null)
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
      await nextPaint()
      // Same frame rate as the preview, so the playhead's frame is the export's.
      const blob = await withOutputScene({ fps: session.fps }, (tl) =>
        exportStill({
          mod: modRef.current,
          format: stillFormat,
          timeline: tl,
          background: backgroundRef.current,
          frame: headFrame,
        }),
      )
      save(blob, `cyclemetry.${stillFormat}`)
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
      await nextPaint()
      const blob = await withOutputScene({ fps: outFps }, (tl) =>
        exportVideo({
          mod: modRef.current,
          format: videoFormat,
          timeline: tl,
          background: backgroundRef.current,
          onProgress: setProgress,
          shouldCancel: () => cancelRef.current,
        }),
      )
      save(blob, `cyclemetry.${videoFormat}`)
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
  const domain = clipSeconds ?? (seconds || MAX_OVERLAY_SECONDS)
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
          <img src="/logo.svg" alt="" width="24" height="24" />
          <span className="head-brand wide-only">Cyclemetry</span>
        </a>
        <span className="head-sep wide-only" aria-hidden="true" />
        <h1>Overlay editor</h1>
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
              {/* Busy and ready sit on top of each other so one fades into the
                  other without the text jumping. The button's disabled state
                  picks which one shows. */}
              <span className="empty-swap" aria-hidden="true">
                <span className="empty-loader when-busy">
                  <svg viewBox="24 24 464 464">
                    <path
                      fill="#8A8A8A"
                      d="M404.49 404.49A210 210 0 0 1 118.23 414.49L183.83 339.02A110 110 0 0 0 333.78 333.78Z"
                    />
                    <path
                      fill="#DC143C"
                      d="M97.51 393.77A210 210 0 0 1 404.49 107.51L333.78 178.22A110 110 0 0 0 172.98 328.17Z"
                    />
                  </svg>
                </span>
                <span className="empty-glyph when-ready">↑</span>
              </span>
              <span className="empty-swap">
                <span className="empty-text when-busy">{status}</span>
                <span className="empty-text when-ready">
                  Add your activity
                  <span className="empty-sub wide-only">
                    Drop a GPX, FIT, or TCX file anywhere, or click to choose
                  </span>
                  <span className="empty-sub phone-only">
                    From a file or Intervals.icu. It stays on your device.
                  </span>
                </span>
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
            {clipSeconds != null ? (
              <>
                <RangeBar
                  domain={domain}
                  start={startSeconds}
                  end={Math.min(overlayEnd, domain)}
                  minLength={MIN_OVERLAY_SECONDS}
                  maxLength={Math.min(MAX_OVERLAY_SECONDS, domain)}
                  disabled={busy || exporting}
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
              </>
            ) : (
              <>
                <SeekBar
                  domain={domain}
                  value={headSeconds}
                  disabled={busy || exporting}
                  headRef={headRef}
                  onSeek={seekTo}
                />
                <div className="phone-only">
                  <div className="timing-read">
                    <span>0s</span>
                    {mode === 'still' && (
                      <span className="timing-len">still · {headSeconds.toFixed(1)}s</span>
                    )}
                    <span>{seconds.toFixed(1)}s</span>
                  </div>
                </div>
              </>
            )}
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
            label="Photo or clip"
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

              {session && overlaySeconds != null && mode === 'video' &&
                (clipSeconds == null ? (
                  <LengthField value={overlaySeconds} onChange={setLength} />
                ) : (
                  <div className="len">
                    <span className="len-label">
                      Length<span className="phone-only"> · same as clip</span>
                    </span>
                    <span className="len-fixed">
                      {seconds.toFixed(1)} sec<span className="wide-only">, same as your clip</span>
                    </span>
                  </div>
                ))}

              {session && (
                <div className="outs">
                  <OutputSelect
                    label="Size"
                    value={outWidth}
                    options={OUTPUT_WIDTHS.map((w) => {
                      const { width, height } = outputSize(template, w)
                      return { value: w, label: `${width} × ${height}` }
                    })}
                    onChange={(v) => changeOutput(setOutWidth, Number(v))}
                  />
                  {mode === 'video' && (
                    <OutputSelect
                      label="Frame rate"
                      value={outFps}
                      options={OUTPUT_FPS.map((f) => ({ value: f, label: `${f} fps` }))}
                      onChange={(v) => changeOutput(setOutFps, Number(v))}
                    />
                  )}
                  <span className="out-noted">
                    <OutputSelect
                      label="Format"
                      value={mode === 'still' ? stillFormat : videoFormat}
                      options={Object.entries(
                        mode === 'still' ? STILL_FORMATS : VIDEO_FORMATS,
                      ).map(([value, { label }]) => ({ value, label }))}
                      onChange={(v) =>
                        changeOutput(mode === 'still' ? setStillFormat : setVideoFormat, v)
                      }
                    />
                    <FormatInfo formats={mode === 'still' ? STILL_FORMATS : VIDEO_FORMATS} />
                  </span>
                </div>
              )}

              <button
                type="button"
                className="btn"
                disabled={!session || busy}
                onClick={mode === 'still' ? onExportStill : onExportVideo}
              >
                {!session
                  ? 'Export'
                  : mode === 'still'
                    ? `Export ${STILL_FORMATS[stillFormat].label} · ${headSeconds.toFixed(1)}s`
                    : `Export ${VIDEO_FORMATS[videoFormat].label} · ${seconds.toFixed(1)}s`}
              </button>

              {!session && <p className="msg wide-only">Add an activity to export.</p>}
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

/* Busy fades out fast, ready settles in. Going back to busy waits a beat, so a
   quick template switch never flashes the loader; the first paint doesn't wait. */
.empty-swap { display: grid; justify-items: center; }
.empty-swap > * {
  grid-area: 1 / 1;
  transition: opacity 250ms ease-out, transform 250ms ease-out, visibility 250ms;
}
.empty:not(:disabled) .when-busy,
.empty:disabled .when-ready {
  opacity: 0;
  visibility: hidden;
  transition-duration: 150ms;
}
.empty:not(:disabled) .empty-loader,
.empty:disabled .empty-glyph { transform: scale(0.92); }
.empty:disabled .empty-swap > * { transition-delay: 150ms; }

/* The logo's gauge, spinning. The turn is on the svg box rather than its paths,
   so the compositor runs it and it stays smooth while the engine compiles. */
.empty-loader { width: 44px; height: 44px; }
.empty-loader svg { display: block; width: 100%; height: 100%; animation: empty-spin 800ms linear infinite; }
.empty:not(:disabled) .empty-loader svg { animation-play-state: paused; }
@keyframes empty-spin { to { transform: rotate(360deg); } }
@keyframes empty-pulse { 50% { opacity: 0.4; } }
@media (prefers-reduced-motion: reduce) {
  .empty-loader svg { animation: empty-pulse 1600ms ease-in-out infinite; }
  .empty .empty-loader, .empty .empty-glyph { transform: none; }
}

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
  left: var(--head, 0%);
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
  transition: transform 150ms cubic-bezier(0.23, 1, 0.32, 1);
}
.scrub-head.scrub-live::after { transform: translateX(-50%) scale(1.2); }
/* No clip: one plain scrubber, pressable anywhere along its height. */
.scrub-plain { padding: 19px 0; cursor: pointer; }
.scrub-plain + .phone-only { margin-top: -12px; }
.scrub-plain .scrub-fill { width: var(--head, 0%); height: 100%; border-radius: 3px; background: #A7A7A7; }
.scrub-plain .scrub-head { top: 50%; width: 0; height: 0; }
.scrub-plain .scrub-head::after { top: 0; width: 14px; height: 14px; transform: translate(-50%, -50%); }
.scrub-plain .scrub-head.scrub-live::after { transform: translate(-50%, -50%) scale(1.2); }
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
  background: #333333;
  color: #FAFAFA;
  font-size: 13px;
  font-weight: 500;
  transition: background 150ms ease-out;
}
@media (hover: hover) and (pointer: fine) { .tile-hit:hover:not(:disabled) .tile-cta { background: #3D3D3D; } }

/* Where a ride comes from. The file button is crimson until there's a ride;
   then Export takes over as the one crimson button on the page. */
.tile-now { display: flex; align-items: center; gap: 8px; padding: 12px 14px 2px; }
.tile-now .tile-label { min-width: 0; }
.tile-check { flex: none; fill: none; stroke: #22C55E; stroke-width: 2; stroke-linecap: round; stroke-linejoin: round; }
.sources { display: flex; flex-direction: column; gap: 8px; padding: 8px; }
.source {
  display: flex;
  align-items: center;
  gap: 12px;
  width: 100%;
  min-width: 0;
  min-height: 56px;
  padding: 8px 12px;
  border: 0;
  border-radius: 8px;
  background: #333333;
  color: #FAFAFA;
  text-align: left;
  cursor: pointer;
  transition: background 150ms ease-out;
}
.source:disabled { cursor: not-allowed; }
.source .tile-label { font-weight: 500; }
.source .tile-hint { color: #A7A7A7; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.source-icon { flex: none; width: 24px; height: 24px; border-radius: 6px; }
svg.source-icon { fill: none; stroke: currentColor; stroke-width: 2; stroke-linecap: round; stroke-linejoin: round; }
.source-main { background: #DC143C; }
.source-main .tile-hint { color: rgba(255,255,255,0.85); }
.source-open { box-shadow: inset 0 0 0 1px #A7A7A7; }
@media (hover: hover) and (pointer: fine) {
  .source:hover:not(:disabled) { background: #3D3D3D; }
  .source-main:hover:not(:disabled) { background: #F04060; }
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

/* Intervals.icu, under the sources: the key form, then the rides. */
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
.icu-row .icu-connect { background: #333333; color: #FAFAFA; font-weight: 500; }
.icu-row .icu-connect-main { background: #DC143C; }
.icu-row .icu-connect:disabled { background: #242424; color: #6F6F6F; cursor: not-allowed; }
@media (hover: hover) and (pointer: fine) {
  .icu-row .icu-connect:hover:not(:disabled) { background: #3D3D3D; }
  .icu-row .icu-connect-main:hover:not(:disabled) { background: #F04060; }
}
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
.icu-more {
  display: block;
  width: calc(100% - 24px);
  min-height: 36px;
  margin: 6px 12px 12px;
  border: 0;
  border-radius: 8px;
  background: #242424;
  color: #FAFAFA;
  font-size: 13px;
  font-weight: 500;
  cursor: pointer;
  transition: background 150ms ease-out, transform 150ms cubic-bezier(0.23, 1, 0.32, 1);
}
/* 6px here + 10px in the buttons lines their text up with the rides above. */
.icu-foot {
  display: flex;
  gap: 8px;
  padding: 6px;
  border-top: 1px solid rgba(255,255,255,0.06);
}
.icu-link {
  min-height: 32px;
  padding: 0 10px;
  border: 0;
  border-radius: 6px;
  background: none;
  color: #A7A7A7;
  font-size: 13px;
  white-space: nowrap;
  cursor: pointer;
  transition: background 150ms ease-out, color 150ms ease-out, transform 150ms cubic-bezier(0.23, 1, 0.32, 1);
}
@media (hover: hover) and (pointer: fine) {
  .icu-more:hover:not(:disabled) { background: #333333; }
  .icu-link:hover:not(:disabled) { background: #242424; color: #FAFAFA; }
}
.icu-more:disabled, .icu-link:disabled { cursor: not-allowed; opacity: 0.5; }
@media (prefers-reduced-motion: no-preference) {
  .icu-more:active:not(:disabled), .icu-link:active:not(:disabled) { transform: scale(0.97); }
}
.icu-disconnect { margin-left: auto; }
.icu-refresh { display: flex; align-items: center; gap: 6px; }
.icu-refresh svg { flex: none; fill: none; stroke: currentColor; stroke-width: 2; stroke-linecap: round; stroke-linejoin: round; }
.icu-spin { animation: empty-spin 800ms linear infinite; }
@media (prefers-reduced-motion: reduce) { .icu-spin { animation: empty-pulse 1600ms ease-in-out infinite; } }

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

/* How long the export runs. */
.len { display: flex; align-items: center; justify-content: space-between; gap: 12px; min-height: 40px; padding: 0 2px 0 4px; }
.len-label { font-size: 13px; font-weight: 500; color: #A7A7A7; }
.len-fixed { font-size: 13px; color: #A7A7A7; font-variant-numeric: tabular-nums; }
.len-field { display: flex; align-items: center; gap: 4px; }
.len-step {
  width: 36px;
  height: 36px;
  border: 0;
  border-radius: 8px;
  background: #333333;
  color: #FAFAFA;
  font-size: 18px;
  line-height: 1;
  cursor: pointer;
  transition: background 150ms ease-out;
}
@media (hover: hover) and (pointer: fine) { .len-step:hover:not(:disabled) { background: #3D3D3D; } }
.len-step:disabled { background: #242424; color: #6F6F6F; cursor: not-allowed; }
.len-value {
  display: flex;
  align-items: center;
  gap: 4px;
  height: 36px;
  padding: 0 10px 0 4px;
  border-radius: 6px;
  background: #1C1C1C;
  color: #A7A7A7;
  font-size: 12px;
}
.len-value:focus-within { box-shadow: 0 0 0 1px #A7A7A7; }
.len-input {
  width: 44px;
  border: 0;
  background: none;
  color: #FAFAFA;
  font-family: var(--font-mono);
  font-size: 16px; /* under 16px, iOS zooms the page on focus */
  font-variant-numeric: tabular-nums;
  text-align: right;
  outline: none;
}
.bar { height: 6px; border-radius: 3px; background: #242424; overflow: hidden; }
.bar-fill { height: 100%; background: #DC143C; transition: width 150ms ease-out; }
/* Size, frame rate, format. */
.outs { display: flex; gap: 4px; }
.out { position: relative; flex: 1 1 auto; min-width: 0; }
.out-noted { display: flex; flex: 1 1 auto; gap: 4px; min-width: 0; }
.out-select {
  appearance: none;
  width: 100%;
  height: 36px;
  padding: 0 18px 0 8px;
  border: 0;
  border-radius: 8px;
  background: #333333;
  color: #FAFAFA;
  font: inherit;
  font-size: 13px;
  font-weight: 500;
  font-variant-numeric: tabular-nums;
  text-overflow: ellipsis;
  cursor: pointer;
  transition: background 150ms ease-out;
}
.out-select:focus-visible { outline: 1px solid #A7A7A7; outline-offset: 1px; }
@media (hover: hover) and (pointer: fine) { .out-select:hover { background: #3D3D3D; } }
.out-select option { background: #242424; color: #FAFAFA; }
.out-info {
  flex: none;
  display: grid;
  place-items: center;
  width: 24px;
  height: 36px;
  margin: 0 -4px; /* the icon sits flush with the row; only its hit area spills over */
  padding: 0;
  border: 0;
  border-radius: 6px;
  background: none;
  color: #A7A7A7;
  cursor: pointer;
  transition: color 150ms ease-out;
}
.out-info:focus-visible { outline: 1px solid #A7A7A7; }
.out-info[aria-expanded='true'], .out-info:has(+ :popover-open) { color: #FAFAFA; }
.out-info svg { fill: none; stroke: currentColor; stroke-width: 1.5; stroke-linecap: round; }
.out-notes {
  position: fixed;
  inset: auto;
  width: max-content;
  max-width: min(288px, calc(100vw - 24px));
  margin: 0;
  padding: 12px 14px;
  border: 1px solid rgba(255,255,255,0.06);
  border-radius: 10px;
  background: #242424;
  box-shadow: 0 8px 24px rgba(0,0,0,0.5);
  color: #A7A7A7;
  font-size: 13px;
  line-height: 18px;
  opacity: 0;
  transform: scale(0.97);
  transform-origin: calc(100% - 8px) 100%;
  transition: opacity 125ms cubic-bezier(0.23, 1, 0.32, 1), transform 125ms cubic-bezier(0.23, 1, 0.32, 1),
    display 125ms allow-discrete, overlay 125ms allow-discrete;
}
.out-notes:popover-open { opacity: 1; transform: none; }
@starting-style { .out-notes:popover-open { opacity: 0; transform: scale(0.97); } }
@media (prefers-reduced-motion: reduce) { .out-notes { transform: none; } }
.out-notes dl { display: grid; gap: 10px; margin: 0; }
.out-notes dl > div { display: grid; grid-template-columns: 44px 1fr; gap: 8px; }
.out-notes dt { color: #FAFAFA; font-weight: 500; }
.out-notes dd { margin: 0; }
.out-caret {
  position: absolute;
  top: 50%;
  right: 6px;
  transform: translateY(-50%);
  fill: none;
  stroke: #A7A7A7;
  stroke-width: 1.5;
  stroke-linecap: round;
  stroke-linejoin: round;
  pointer-events: none;
}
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
.phone-only, .dock, .sheet-scrim { display: none; }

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
  .icu-more, .icu-link { min-height: 44px; }
  .sheet-scroll { max-height: 50dvh; overscroll-behavior: contain; touch-action: pan-y; }
  .source { min-height: 64px; }
  .sources-away { display: none; }

  /* Export options: labelled tiles, two across, each one big target. */
  .export { --tile: 60px; display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); align-items: start; gap: 8px; }
  .export > * { grid-column: 1 / -1; }
  .export > .seg, .outs > :last-child { margin-bottom: 4px; }
  .export > .len { grid-column: auto; }
  .outs { display: contents; }
  .out-select, .len { height: var(--tile); border-radius: 10px; background: #1C1C1C; }
  .out-label, .len-label {
    position: absolute;
    top: calc(var(--tile) / 2 - 20px);
    left: 12px;
    color: #A7A7A7;
    font-size: 12px;
    font-weight: 400;
    line-height: 16px;
    white-space: nowrap;
  }
  .out-label { z-index: 1; pointer-events: none; }
  .out-select {
    display: block;
    padding: 18px 32px 0 12px;
    font-size: 16px; /* under 16px, iOS zooms the page on focus */
  }
  .out-select:active { background: #242424; }
  .out-caret { right: 14px; }
  /* The "i" shares the format tile, at its far end. */
  .out-noted { display: grid; }
  .out-noted > .out, .out-noted > .out-info { grid-area: 1 / 1; }
  .out-noted .out-caret { right: 46px; }
  .out-info { position: relative; justify-self: end; width: 44px; height: var(--tile); margin: 0; }

  .len { position: relative; min-height: 0; padding: 0; }
  .len-field { width: 100%; height: 100%; padding-right: 10px; }
  .len-value {
    order: -1; /* reads like the other tiles, with both steps under one thumb */
    align-items: baseline;
    gap: 2px;
    height: auto;
    margin-right: auto;
    padding: 18px 0 0 12px;
    background: none;
    line-height: 20px;
  }
  .len-value:focus-within { box-shadow: none; }
  .len:has(.len-input:focus) { box-shadow: 0 0 0 1px #A7A7A7; }
  .len-input {
    width: calc(var(--chars) * 1ch + 2px);
    padding: 0;
    font-family: inherit;
    font-weight: 500;
    text-align: left;
  }
  .len-step { position: relative; flex: none; }
  .len-step::before { content: ''; position: absolute; inset: -12px -2px; } /* full tile height to a thumb */
  .len:has(.len-fixed) { background: #121212; } /* set by the clip, so it doesn't look pressable */
  .len-fixed { padding: 18px 0 0 12px; font-size: 16px; font-weight: 500; line-height: 20px; }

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

  /* Once there's a ride, the sources shrink to a pair for swapping it. */
  .sources-loaded { display: grid; grid-template-columns: auto 1fr; }
  .sources-loaded .source { min-height: 40px; gap: 8px; padding: 6px 12px 6px 10px; }
  .sources-loaded .source-icon { width: 18px; height: 18px; border-radius: 4px; }
  .sources-loaded .tile-label { font-size: 13px; }
  .sources-loaded .tile-hint { display: none; }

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
  .empty-glyph, .empty-loader { width: 52px; height: 52px; }
  .empty-glyph { font-size: 20px; }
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

/* ...and when that column is short too, templates shrink to rows of names so
   Export still fits under them. */
@media (min-width: 768px) and (max-width: 1119px) and (max-height: 860px) {
  .side-right { gap: 8px; overflow-y: auto; }
  .panel-template {
    flex: none;
    display: flex;
    flex-flow: row wrap;
    gap: 4px;
    overflow: visible;
  }
  .panel-template .side-label { position: static; flex: 0 0 100%; padding-bottom: 2px; }
  .card { flex: 1 1 28%; width: auto; justify-content: center; min-height: 30px; padding: 3px 6px; }
  .card-thumb, .card-blurb { display: none; }
  .card-name { font-size: 12px; text-align: center; }
}

/* Thumbs. What you see grows a little; what you can press grows a lot, into
   space the timeline already has. With a clip, the strip above the track moves
   the playhead, and everything from the track down retimes the overlay. */
@media (max-width: 767px), (pointer: coarse) {
  .scrub { padding-top: 34px; }
  .scrub-seek { top: -42px; height: 34px; }
  .scrub-window::before { content: ''; position: absolute; inset: -8px 0 -30px; }
  /* Handles reach outward more than in, so a short overlay keeps room between them. */
  .scrub-grip { top: -12px; width: 38px; height: 48px; transform: translateX(-24px); }
  .scrub-grip + .scrub-grip { transform: translateX(-14px); }
  .scrub-grip::after { top: 15px; left: 24px; width: 12px; height: 28px; border-radius: 6px; }
  .scrub-grip + .scrub-grip::after { left: 14px; }
  .scrub-head { top: -26px; height: 32px; }
  .scrub-head::after { top: -8px; width: 20px; height: 20px; }
  .scrub-plain { padding: 19px 0; }
  .scrub-plain .scrub-head::after { top: 0; width: 24px; height: 24px; }
  .timing-read, .scrub-plain + .phone-only { pointer-events: none; } /* the hit areas run underneath it */
}
@media (max-width: 767px) {
  .scrub-seek { top: -50px; height: 42px; }
  /* No clip: the whole card is the slider. The margins cancel the extra padding. */
  .scrub-plain { margin: -16px -16px -28px; padding: 35px 16px 47px; }
}
/* Short screens, which includes most phones once the browser's bars are showing:
   the preview matters more than the breathing room. The 0s and total under a plain
   slider go too, since the length is on the tile below. */
@media (max-width: 767px) and (max-height: 720px) {
  .export { --tile: 50px; }
  .create[data-panel='export'] .timing:has(.scrub-plain) { padding: 8px 16px; }
  .create[data-panel='export'] .scrub-plain { margin: -8px -16px; padding: 22px 16px; }
  .create[data-panel='export'] .scrub-plain + .phone-only { display: none; }
}
@media (max-width: 359px) {
  .len-value > span { display: none; } /* "sec" doesn't fit beside 12.5 */
}
`
