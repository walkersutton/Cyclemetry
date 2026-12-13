// Intervals.icu import, straight from the browser: their API allows cross-origin
// calls, so the athlete's personal API key goes from this page to intervals.icu
// and never touches a server of ours. Mirrors src-tauri/src/intervals.rs.
//
// The key grants read/write access to the athlete's account. It lives in
// localStorage, which any script on this origin can read, so keep third-party
// scripts off the site for as long as this feature exists.

const BASE_URL = 'https://intervals.icu/api/v1'
const STORAGE_KEY = 'cyclemetry.intervals'

/** Rides per "Show more". The API pages by date range + limit, not by offset. */
export const PAGE_SIZE = 10

/** How long a fetched list counts as current. Older ones still show, then update. */
const FRESH_MS = 5 * 60_000

// The last list fetched, in memory only, so reopening the panel doesn't refetch.
let cached = null // { apiKey, rides, hasMore, fetchedAt }
let cacheEpoch = 0 // bumped on disconnect so a late response can't refill it

/** The last list fetched with this key, or null. `stale` means it's due an update. */
export function cachedRides(apiKey) {
  if (cached?.apiKey !== apiKey) return null
  const { rides, hasMore, fetchedAt } = cached
  return { rides, hasMore, stale: Date.now() - fetchedAt > FRESH_MS }
}

export function loadConnection() {
  try {
    const stored = JSON.parse(localStorage.getItem(STORAGE_KEY))
    return stored?.apiKey ? stored : null
  } catch {
    return null
  }
}

export function disconnect() {
  cached = null
  cacheEpoch++
  try {
    localStorage.removeItem(STORAGE_KEY)
  } catch {
    // storage is blocked, so nothing was saved either
  }
}

async function get(path, apiKey) {
  let response
  try {
    response = await fetch(`${BASE_URL}${path}`, {
      headers: { Authorization: `Basic ${btoa(`API_KEY:${apiKey}`)}` },
      credentials: 'omit',
      cache: 'no-store',
    })
  } catch {
    throw new Error("Couldn't reach Intervals.icu. Check your connection and try again.")
  }
  if (response.status === 401 || response.status === 403) {
    throw new Error(
      "Intervals.icu didn't accept the API key. Check it under Developer Settings, then connect again.",
    )
  }
  if (response.status === 429) {
    throw new Error('Intervals.icu rate limit reached. Wait a minute and try again.')
  }
  return response
}

function requireOk(response, what) {
  if (!response.ok) throw new Error(`Intervals.icu ${what} failed (HTTP ${response.status})`)
}

/** Check the key (athlete 0 is whoever owns it) and save it only once it works. */
export async function connect(input) {
  const apiKey = input.trim()
  // btoa throws on anything outside Latin-1, and a real key is plain ASCII.
  if (!/^[\x21-\x7e]+$/.test(apiKey)) throw new Error("That doesn't look like an API key.")
  const response = await get('/athlete/0', apiKey)
  requireOk(response, 'key check')
  const athlete = await response.json()
  const name =
    athlete.name?.trim() || [athlete.firstname, athlete.lastname].filter(Boolean).join(' ')
  const connection = { apiKey, athlete: name || null }
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(connection))
  } catch {
    // Storage is blocked (private window): the key still works until reload.
  }
  return connection
}

function toRide(activity) {
  return {
    id: String(activity.id),
    name: activity.name?.trim() || activity.type || 'Activity',
    start: activity.start_date_local ?? activity.start_date ?? '',
    seconds: activity.elapsed_time || activity.moving_time || null,
    meters: activity.distance || null,
    // Strava's API terms stop Intervals.icu from sharing rides it synced there.
    unavailable: activity.source === 'STRAVA' || Boolean(activity._note),
  }
}

/** The newest `limit` activities, and whether older ones may exist. */
export async function listRides(apiKey, limit) {
  const epoch = cacheEpoch
  // `newest` is a local date; tomorrow covers every time zone's "today".
  const newest = new Date(Date.now() + 86_400_000).toISOString().slice(0, 10)
  const response = await get(
    `/athlete/0/activities?oldest=2000-01-01&newest=${newest}&limit=${limit}`,
    apiKey,
  )
  requireOk(response, 'activity listing')
  const activities = await response.json()
  const rides = activities.map(toRide).sort((a, b) => b.start.localeCompare(a.start))
  const page = { rides, hasMore: activities.length >= limit }
  if (epoch === cacheEpoch) cached = { apiKey, ...page, fetchedAt: Date.now() }
  return page
}

/** Downloads come gzip-compressed; plain files pass through. */
async function maybeGunzip(buffer) {
  const head = new Uint8Array(buffer, 0, Math.min(2, buffer.byteLength))
  if (head[0] !== 0x1f || head[1] !== 0x8b) return buffer
  const stream = new Blob([buffer]).stream().pipeThrough(new DecompressionStream('gzip'))
  return new Response(stream).arrayBuffer()
}

/** Fetch a ride's recording as a File, ready for the same path as a picked one. */
export async function downloadRide(apiKey, ride) {
  const id = encodeURIComponent(ride.id)
  // The original recording first; fit-file is Intervals.icu's own export, for
  // activities with no stored original.
  for (const path of [`/activity/${id}/file`, `/activity/${id}/fit-file`]) {
    const response = await get(path, apiKey)
    if (response.status === 404) continue
    requireOk(response, 'download')
    const buffer = await maybeGunzip(await response.arrayBuffer())
    // No extension on the name: the ride's format is sniffed from its bytes.
    if (buffer.byteLength > 0) return new File([buffer], ride.name)
  }
  throw new Error('Intervals.icu has no recorded file for this activity.')
}
