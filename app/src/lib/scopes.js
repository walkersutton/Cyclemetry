/**
 * Which part of the ride something covers. One set of names for every place
 * that asks: the timeline's "Plots show", a plot's override of it, and summary
 * metrics. "Range" is the trimmed range set on the timeline.
 */
export const SCOPES = [
  { value: 'overlay', label: 'Range' },
  { value: 'activity', label: 'Whole activity' },
]

/** @param {'overlay'|'activity'} value */
export const scopeLabel = (value) =>
  SCOPES.find((s) => s.value === value)?.label ?? value
