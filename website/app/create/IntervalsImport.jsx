'use client'

import { useEffect, useRef, useState } from 'react'
import {
  cachedRides,
  connect,
  disconnect,
  downloadRide,
  listRides,
  PAGE_SIZE,
} from './lib/intervals'

const SETTINGS_URL = 'https://intervals.icu/settings'

function rideMeta(ride) {
  if (ride.unavailable) return "Synced from Strava, can't import"
  // Wall-clock time where the ride happened, so don't shift it to this time zone.
  const date = new Date(`${ride.start.slice(0, 10)}T00:00:00`)
  const parts = []
  if (!Number.isNaN(date.getTime())) {
    parts.push(date.toLocaleDateString([], { month: 'short', day: 'numeric', year: 'numeric' }))
  }
  if (ride.meters) {
    parts.push(
      navigator.language === 'en-US'
        ? `${(ride.meters / 1609.344).toFixed(1)} mi`
        : `${(ride.meters / 1000).toFixed(1)} km`,
    )
  }
  if (ride.seconds) {
    const minutes = Math.round(ride.seconds / 60)
    parts.push(minutes >= 60 ? `${Math.floor(minutes / 60)}h ${minutes % 60}m` : `${minutes}m`)
  }
  return parts.join(' · ')
}

/**
 * The Intervals.icu side of the ride tile: the key form, then the ride list.
 * `onPick` gets the same File a file input gives.
 */
export default function IntervalsImport({
  connection,
  onConnection,
  onPick,
  primary,
  disabled,
}) {
  const [apiKey, setApiKey] = useState('')
  const [saved] = useState(() => connection && cachedRides(connection.apiKey))
  const [rides, setRides] = useState(saved?.rides ?? null) // null until the first page arrives
  const [hasMore, setHasMore] = useState(saved?.hasMore ?? false)
  const [pending, setPending] = useState(null) // 'connect' | 'refresh' | 'more' | a ride id
  const [error, setError] = useState(null)
  const runRef = useRef(0) // bumped on disconnect or close so a late response can't land

  useEffect(() => {
    // A recent list is used as is; an old one shows while it updates.
    if (connection && (!saved || saved.stale)) onRefresh()
    return () => {
      runRef.current++
    }
    // Only on open: connecting fetches its own first page.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  async function run(what, task) {
    const id = ++runRef.current
    setPending(what)
    setError(null)
    try {
      await task(() => id === runRef.current)
    } catch (e) {
      if (id === runRef.current) setError(String(e?.message ?? e))
    } finally {
      if (id === runRef.current) setPending(null)
    }
  }

  async function fetchRides(key, limit, isCurrent) {
    const page = await listRides(key, limit)
    if (!isCurrent()) return
    setRides(page.rides)
    setHasMore(page.hasMore)
  }

  /** Fetch the newest rides again, keeping as many as are on show. */
  function onRefresh() {
    run('refresh', (isCurrent) =>
      fetchRides(connection.apiKey, Math.max(rides?.length ?? 0, PAGE_SIZE), isCurrent),
    )
  }

  function onShowMore() {
    run('more', (isCurrent) =>
      fetchRides(connection.apiKey, rides.length + PAGE_SIZE, isCurrent),
    )
  }

  function onConnect(e) {
    e.preventDefault()
    run('connect', async (isCurrent) => {
      const made = await connect(apiKey)
      onConnection(made)
      if (!isCurrent()) return
      setApiKey('')
      setPending('refresh')
      await fetchRides(made.apiKey, PAGE_SIZE, isCurrent)
    })
  }

  function onDisconnect() {
    runRef.current++
    disconnect()
    onConnection(null)
    setRides(null)
    setHasMore(false)
    setPending(null)
    setError(null)
  }

  function onRide(ride) {
    run(ride.id, async (isCurrent) => {
      const file = await downloadRide(connection.apiKey, ride)
      if (isCurrent()) onPick(file)
    })
  }

  // A list being fetched doesn't block picking from the one already on show.
  const listing = pending === 'refresh' || pending === 'more'

  if (!connection) {
    return (
      <form className="icu-body" onSubmit={onConnect}>
        <p className="msg">
          Paste your API key from{' '}
          <a href={SETTINGS_URL} target="_blank" rel="noopener noreferrer">
            Intervals.icu settings
          </a>
          , under Developer Settings.
        </p>
        <div className="icu-row">
          <input
            className="icu-input"
            type="password"
            value={apiKey}
            onChange={(e) => setApiKey(e.target.value)}
            placeholder="API key"
            aria-label="Intervals.icu API key"
            autoComplete="off"
            spellCheck={false}
            autoFocus
          />
          <button
            type="submit"
            className={`btn-ghost icu-connect${primary ? ' icu-connect-main' : ''}`}
            disabled={!apiKey.trim() || disabled || pending != null}
          >
            {pending === 'connect' ? 'Checking…' : 'Connect'}
          </button>
        </div>
        {error ? (
          <p className="msg msg-error" role="alert">
            {error}
          </p>
        ) : (
          <p className="msg">
            Saved in this browser and only sent to intervals.icu. Disconnect when you&apos;re done on
            a shared computer.
          </p>
        )}
      </form>
    )
  }

  return (
    <>
      <div className="icu-list sheet-scroll">
        {rides?.map((ride) => (
          <button
            key={ride.id}
            type="button"
            className="icu-ride"
            disabled={disabled || (pending != null && !listing) || ride.unavailable}
            onClick={() => onRide(ride)}
          >
            <span className="tile-label">{ride.name}</span>
            <span className="tile-hint">
              {pending === ride.id ? 'Importing…' : rideMeta(ride)}
            </span>
          </button>
        ))}
        {rides?.length === 0 && <p className="msg icu-note">No activities found.</p>}
        {!rides && pending && <p className="msg icu-note">Loading activities…</p>}
        {rides && hasMore && (
          <button
            type="button"
            className="icu-more"
            disabled={disabled || pending != null}
            onClick={onShowMore}
          >
            {pending === 'more' ? 'Loading…' : 'Show more'}
          </button>
        )}
      </div>
      {error && (
        <p className="msg msg-error icu-note" role="alert">
          {error}
        </p>
      )}
      <div className="icu-foot">
        {!rides && !pending && (
          <button type="button" className="icu-link" disabled={disabled} onClick={onRefresh}>
            Try again
          </button>
        )}
        {rides && (
          <button
            type="button"
            className="icu-link icu-refresh"
            disabled={disabled || pending != null}
            onClick={onRefresh}
          >
            <svg
              className={pending === 'refresh' ? 'icu-spin' : undefined}
              viewBox="0 0 24 24"
              width="14"
              height="14"
              aria-hidden="true"
            >
              <path d="M20 11a8 8 0 1 0-2.3 6.7M20 4v7h-7" />
            </svg>
            Refresh
          </button>
        )}
        <button type="button" className="icu-link icu-disconnect" onClick={onDisconnect}>
          Disconnect
        </button>
      </div>
    </>
  )
}
