'use client'

import { useEffect, useRef, useState } from 'react'
import IntervalsImport from './IntervalsImport'
import { loadConnection } from './lib/intervals'

/**
 * The one place a ride comes in. Tapping it asks where from: a file on this
 * device or Intervals.icu. Dropping a file on it skips the question.
 *
 * On phones this sits in a drawer the dock has already opened, so the header goes
 * and the two sources are always showing (CSS does both).
 */
export default function RideTile({ file, onPick, disabled, openRef, sheetOpen }) {
  const inputRef = useRef(null)
  const [view, setView] = useState(null) // null (closed) | 'source' | 'intervals'
  const [connection, setConnection] = useState(null)
  const [dragging, setDragging] = useState(false)

  // localStorage only exists in the browser, so read it after hydration.
  useEffect(() => setConnection(loadConnection()), [])

  // The drawer always opens on the question, not wherever it was left.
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
      <button
        type="button"
        className="tile-hit"
        disabled={disabled}
        aria-expanded={view != null}
        onClick={() => setView(view ? null : 'source')}
      >
        <span className="tile-text">
          <span className="tile-label">{file ?? 'No activity yet'}</span>
          <span className="tile-hint">
            {file ? (
              <>
                <span className="phone-only">Tap to replace</span>
                <span className="wide-only">Click or drop a file to replace</span>
              </>
            ) : (
              'From a file or Intervals.icu'
            )}
          </span>
        </span>
        <span className="tile-cta">{view ? 'Close' : file ? 'Change' : 'Choose'}</span>
      </button>

      {view !== 'intervals' && (
        <div className={`icu-list${view === null ? ' sources-closed' : ''}`}>
          <button
            type="button"
            className="icu-ride source"
            disabled={disabled}
            onClick={() => inputRef.current?.click()}
          >
            <span className="tile-label">Choose a file</span>
            <span className="tile-hint">GPX, FIT, or TCX from Garmin, Wahoo, Strava</span>
          </button>
          <button
            type="button"
            className="icu-ride source"
            disabled={disabled}
            onClick={() => setView('intervals')}
          >
            <span className="tile-label">Intervals.icu</span>
            <span className="tile-hint">
              {connection
                ? `Connected${connection.athlete ? ` as ${connection.athlete}` : ''}`
                : 'Import a recent activity with your API key'}
            </span>
          </button>
        </div>
      )}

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
