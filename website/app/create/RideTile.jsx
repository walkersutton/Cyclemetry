'use client'

import { useEffect, useRef, useState } from 'react'
import IntervalsImport from './IntervalsImport'
import { loadConnection } from './lib/intervals'

/**
 * The one place a ride comes in. Both sources, a file on this device and
 * Intervals.icu, are always one press away; dropping a file works too. Until a
 * ride is loaded the file button is the page's primary action, or Connect while
 * the Intervals.icu form is open.
 *
 * On phones this sits in a drawer, where the Intervals.icu panel replaces the
 * two sources instead of opening under them (CSS does that).
 */
export default function RideTile({ file, onPick, disabled, openRef, sheetOpen }) {
  const inputRef = useRef(null)
  const [view, setView] = useState(null) // null | 'intervals'
  const [connection, setConnection] = useState(null)
  const [dragging, setDragging] = useState(false)

  // localStorage only exists in the browser, so read it after hydration.
  useEffect(() => setConnection(loadConnection()), [])

  // The drawer always opens on the two sources, not wherever it was left.
  useEffect(() => {
    if (sheetOpen) setView(null)
  }, [sheetOpen])

  // The empty stage says "drop a file, or tap to choose", so it goes straight
  // to the file picker.
  useEffect(() => {
    if (openRef) openRef.current = () => inputRef.current?.click()
  }, [openRef])

  function pick(picked) {
    setView(null)
    onPick(picked)
  }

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
        if (dropped && !disabled) pick(dropped)
      }}
    >
      {file && (
        <div className="tile-now wide-only">
          <svg className="tile-check" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
            <path d="m3.5 8.5 3 3 6-7" />
          </svg>
          <span className="tile-label" title={file}>
            {file}
          </span>
        </div>
      )}

      <div
        className={`sources${file ? ' sources-loaded' : ''}${view === 'intervals' ? ' sources-away' : ''}`}
      >
        <button
          type="button"
          className={`source${file || view ? '' : ' source-main'}`}
          disabled={disabled}
          onClick={() => inputRef.current?.click()}
        >
          <svg className="source-icon" viewBox="0 0 24 24" aria-hidden="true">
            <path d="M12 16V4m-5 5 5-5 5 5M4 16v3a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-3" />
          </svg>
          <span className="tile-text">
            <span className="tile-label">
              {file ? (
                <>
                  <span className="phone-only">Choose a file</span>
                  <span className="wide-only">New file</span>
                </>
              ) : (
                'Choose a file'
              )}
            </span>
            <span className="tile-hint">GPX, FIT, or TCX</span>
          </span>
        </button>
        <button
          type="button"
          className={`source${view === 'intervals' ? ' source-open' : ''}`}
          disabled={disabled}
          aria-expanded={view === 'intervals'}
          onClick={() => setView(view === 'intervals' ? null : 'intervals')}
        >
          <img className="source-icon" src="/intervals-icu.svg" alt="" />
          <span className="tile-text">
            <span className="tile-label">Intervals.icu</span>
            <span className="tile-hint">
              {connection
                ? `Connected${connection.athlete ? ` as ${connection.athlete}` : ''}`
                : 'Import a recent activity'}
            </span>
          </span>
        </button>
      </div>

      {view === 'intervals' && (
        <button type="button" className="sheet-back phone-only" onClick={() => setView(null)}>
          ‹ Back
        </button>
      )}
      {view === 'intervals' && (
        <IntervalsImport
          connection={connection}
          onConnection={setConnection}
          onPick={pick}
          primary={!file}
          disabled={disabled}
        />
      )}

      <input
        ref={inputRef}
        type="file"
        accept=".gpx,.fit,.tcx"
        hidden
        onChange={(e) => {
          const picked = e.target.files?.[0]
          e.target.value = '' // let the same file be re-picked
          if (picked) pick(picked)
        }}
      />
    </div>
  )
}
