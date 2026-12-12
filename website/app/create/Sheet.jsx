'use client'

import { useEffect, useRef } from 'react'

/** Where the app-style layout kicks in; the same width the site nav collapses at. */
export const PHONE = '(max-width: 767px)'
/** Everything wider gets the desktop editor: header, two sidebars, and the canvas. */
export const WIDE = '(min-width: 768px)'

const SLIDE_MS = 250
/** Past this share of its height a released sheet closes instead of springing back. */
const DISMISS_RATIO = 0.4
/** …and so does a downward flick at this speed (px/ms), however short. */
const FLICK = 0.5

/**
 * A bottom drawer on phones; on wider screens its children sit in a sidebar
 * under `label` (the title, unless that reads as a phone action).
 * Both come from one <dialog>, so file inputs and half-typed state survive it
 * closing, and the modal parts (focus, Escape, Android's back gesture) are the
 * browser's own.
 *
 * Drag it down to dismiss: the sheet follows the finger 1:1, then a transition
 * finishes the move. Both write styles directly, so no drag frame re-renders.
 */
export default function Sheet({ className = '', title, label, open, onClose, children }) {
  const dialogRef = useRef(null)
  const sheetRef = useRef(null)
  const scrimRef = useRef(null)
  const timerRef = useRef(0)
  const dragRef = useRef(null)
  const draggedRef = useRef(false) // swallows the click that ends a drag

  /** Put the sheet `y` px below its resting place, with the scrim faded to match. */
  function place(y, ms = 0) {
    const sheet = sheetRef.current
    const scrim = scrimRef.current
    const ease = 'cubic-bezier(0.32, 0.72, 0, 1)'
    sheet.style.transition = ms ? `transform ${ms}ms ${ease}` : 'none'
    scrim.style.transition = ms ? `opacity ${ms}ms ${ease}` : 'none'
    sheet.style.transform = `translateY(${y}px)`
    scrim.style.opacity = Math.min(Math.max(1 - y / sheet.offsetHeight, 0), 1)
  }

  function slideMs(ms) {
    return window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 1 : ms
  }

  /** Slide out, then close; the dialog's close event tells the parent. */
  function dismiss(ms = SLIDE_MS) {
    const duration = slideMs(ms)
    place(sheetRef.current.offsetHeight, duration)
    clearTimeout(timerRef.current)
    timerRef.current = setTimeout(() => dialogRef.current?.close(), duration)
  }

  useEffect(() => {
    const dialog = dialogRef.current
    const phone = window.matchMedia(PHONE)
    if (open && phone.matches) {
      clearTimeout(timerRef.current)
      if (!dialog.open) {
        dialog.showModal()
        sheetRef.current.focus({ preventScroll: true }) // not the first button
        place(sheetRef.current.offsetHeight)
        sheetRef.current.getBoundingClientRect() // commit the start position
      }
      place(0, slideMs(SLIDE_MS))
    } else if (dialog.open) {
      dismiss()
    }

    // Rotating or resizing past the breakpoint puts the panel back on the page.
    const onWiden = () => !phone.matches && dialog.open && dialog.close()
    phone.addEventListener('change', onWiden)
    return () => phone.removeEventListener('change', onWiden)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open])

  useEffect(() => () => clearTimeout(timerRef.current), [])

  function onPointerDown(e) {
    draggedRef.current = false
    if (!dialogRef.current.open || !open || !e.isPrimary || e.button !== 0) return
    // Lists keep their native scroll and fields their text selection.
    if (e.target.closest('.sheet-scroll, input')) return
    dragRef.current = { id: e.pointerId, startY: e.clientY, active: false, samples: [] }
  }

  function onPointerMove(e) {
    const drag = dragRef.current
    if (!drag || e.pointerId !== drag.id) return
    if (!drag.active) {
      if (Math.abs(e.clientY - drag.startY) < 6) return // still a tap
      // Catch the sheet wherever it is, even mid-slide.
      clearTimeout(timerRef.current)
      const matrix = new DOMMatrixReadOnly(getComputedStyle(sheetRef.current).transform)
      drag.active = true
      drag.base = matrix.m42
      drag.startY = e.clientY
      draggedRef.current = true
      sheetRef.current.setPointerCapture(e.pointerId)
    }
    drag.samples.push({ y: e.clientY, t: e.timeStamp })
    if (drag.samples.length > 6) drag.samples.shift()
    const y = drag.base + e.clientY - drag.startY
    drag.y = y < 0 ? y * 0.2 : y // rubber-band upward
    place(drag.y)
  }

  function onPointerEnd(e) {
    const drag = dragRef.current
    if (!drag || e.pointerId !== drag.id) return
    dragRef.current = null
    if (!drag.active) return

    // Speed over the last few moves; a pause before lifting isn't a flick.
    const first = drag.samples[0]
    const last = drag.samples[drag.samples.length - 1]
    const paused = e.timeStamp - last.t > 80
    const velocity = paused ? 0 : (last.y - first.y) / Math.max(last.t - first.t, 1)
    const height = sheetRef.current.offsetHeight
    const past = drag.y > height * DISMISS_RATIO && velocity > -0.2
    if (e.type !== 'pointercancel' && (past || velocity > FLICK)) {
      // Leave at the finger's speed when that's quicker than the usual slide.
      const atSpeed = velocity > 0 ? (height - drag.y) / velocity : SLIDE_MS
      dismiss(Math.min(Math.max(atSpeed, 80), SLIDE_MS))
    } else {
      place(0, slideMs(SLIDE_MS))
    }
  }

  return (
    <dialog
      ref={dialogRef}
      className={`panel panel-sheet ${className}`}
      aria-label={title}
      onClose={(e) => {
        if (e.target !== dialogRef.current) return
        clearTimeout(timerRef.current)
        sheetRef.current.removeAttribute('style')
        scrimRef.current.removeAttribute('style')
        onClose()
      }}
      onCancel={(e) => {
        // A dismissed file picker fires `cancel` too, and it bubbles up here.
        if (e.target !== dialogRef.current) return
        e.preventDefault()
        dismiss()
      }}
    >
      <div ref={scrimRef} className="sheet-scrim" onClick={() => dismiss()} />
      <div
        ref={sheetRef}
        className="sheet"
        tabIndex={-1}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerEnd}
        onPointerCancel={onPointerEnd}
        onClickCapture={(e) => {
          if (!draggedRef.current) return
          draggedRef.current = false
          e.preventDefault()
          e.stopPropagation()
        }}
      >
        <div className="sheet-head phone-only">
          <span className="sheet-handle" aria-hidden="true" />
          <span className="sheet-title">{title}</span>
          <button
            type="button"
            className="sheet-close"
            aria-label="Close"
            onClick={() => dismiss()}
          >
            ✕
          </button>
        </div>
        <h2 className="side-label wide-only">{label ?? title}</h2>
        {children}
      </div>
    </dialog>
  )
}
