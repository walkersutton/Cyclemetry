/**
 * Group the sport types Intervals.icu reports (Strava's naming: "GravelRide",
 * "VirtualRun", "NordicSki", …) into the handful of kinds we have icons for.
 * Order matters: the first match wins, so "RollerSki" and "Snowshoe" are
 * tested before anything broader could claim them.
 */
const KINDS = [
  ['snow', /ski|snowboard/i],
  ['walk', /walk|snowshoe/i],
  ['climb', /hike|climb/i],
  ['ride', /ride|cycl|bike|velomobile/i],
  ['paddle', /sail|row|kayak|canoe|paddl/i],
  ['water', /swim|surf|water/i],
  ['run', /run/i],
  ['gym', /weight|crossfit|workout|training|elliptical|stair/i],
  ['yoga', /yoga|pilates/i],
]

/**
 * @param {string|null|undefined} sportType
 * @returns {'ride'|'run'|'walk'|'climb'|'water'|'paddle'|'snow'|'gym'|'yoga'|'other'}
 */
export function sportKind(sportType) {
  if (!sportType) return 'other'
  return KINDS.find(([, re]) => re.test(sportType))?.[0] ?? 'other'
}
