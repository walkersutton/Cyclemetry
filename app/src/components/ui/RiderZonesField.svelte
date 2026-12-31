<script>
  // FTP and heart-rate anchors for "color by zone" on meters, gauges and
  // plots. Like rider weight, each number is only written on Enter or blur, so
  // the "2" of "260" never becomes a real 2 W FTP mid-typing. Zones stay on
  // this device and are never saved into a template.
  import { getContext, untrack } from 'svelte'
  import * as backend from '@/api/backend.js'

  const app = getContext('app')

  let {
    // Whether Intervals.icu is connected, so its zones can be pulled in.
    intervalsConnected = false,
  } = $props()

  const FIELDS = [
    { key: 'ftp', label: 'FTP', unit: 'W', min: 50, max: 700 },
    { key: 'threshold_hr', label: 'Threshold HR', unit: 'bpm', min: 80, max: 230 },
    { key: 'max_hr', label: 'Max HR', unit: 'bpm', min: 80, max: 240 },
  ]

  let drafts = $state({})
  let editing = $state(null)
  let error = $state(null)
  let importing = $state(false)
  let note = $state(null)

  // Follow the saved zones (Settings, an import) without clobbering typing.
  $effect(() => {
    const z = app.riderZones
    untrack(() => {
      const next = {}
      for (const f of FIELDS)
        next[f.key] = editing === f.key ? drafts[f.key] : (z?.[f.key] ?? '')
      drafts = next
    })
  })

  function commit(field) {
    const raw = String(drafts[field.key] ?? '').trim()
    const current = app.riderZones ?? {}
    const next = { ...current, source: 'manual' }
    if (raw === '') {
      delete next[field.key]
    } else {
      const n = Number(raw)
      if (!Number.isFinite(n) || n < field.min || n > field.max) {
        error = `Enter a ${field.label} between ${field.min} and ${field.max} ${field.unit}.`
        return
      }
      if (n === current[field.key]) {
        error = null
        return
      }
      next[field.key] = n
    }
    // Intervals.icu's heart-rate bounds are absolute bpm, so they no longer
    // match once a heart-rate anchor is typed by hand. Power bounds are % of
    // FTP and still hold for a new FTP.
    if (field.key !== 'ftp') delete next.hr_zones
    error = null
    note = null
    app.riderZones = next
  }

  function onKeydown(e, field) {
    if (e.key === 'Enter') {
      e.preventDefault()
      e.stopPropagation()
      commit(field)
    }
  }

  async function useIntervals() {
    importing = true
    error = null
    note = null
    try {
      const z = await backend.intervalsZones()
      app.riderZones = { ...z, source: 'intervals' }
      note = 'Using your Intervals.icu cycling zones.'
    } catch (err) {
      error = err?.message ?? String(err)
    } finally {
      importing = false
    }
  }
</script>

<div class="space-y-2">
  <div class="grid grid-cols-3 gap-2">
    {#each FIELDS as f (f.key)}
      <label class="block space-y-1">
        <span class="text-xs text-zinc-500">{f.label} ({f.unit})</span>
        <input
          type="number"
          min="0"
          step="1"
          inputmode="numeric"
          placeholder="—"
          aria-label="{f.label} in {f.unit}"
          value={drafts[f.key] ?? ''}
          oninput={(e) => {
            drafts[f.key] = e.target.value
            error = null
          }}
          onfocus={() => (editing = f.key)}
          onblur={() => {
            editing = null
            commit(f)
          }}
          onkeydown={(e) => onKeydown(e, f)}
          class="h-7 w-full rounded-[6px] border-0 bg-[var(--panel2)] px-2 font-mono text-sm text-foreground focus:outline-none focus:ring-1 focus:ring-ring"
        />
      </label>
    {/each}
  </div>
  {#if intervalsConnected}
    <button
      type="button"
      onclick={useIntervals}
      disabled={importing}
      class="cursor-pointer text-xs text-primary hover:underline disabled:cursor-not-allowed disabled:opacity-50"
      >{importing ? 'Reading Intervals.icu…' : 'Use my Intervals.icu zones'}</button
    >
  {/if}
  {#if error}
    <p class="text-xs leading-snug text-destructive">{error}</p>
  {:else if note || app.riderZones?.source === 'intervals'}
    <p class="text-xs leading-snug text-zinc-500">
      {note ?? 'Zones from Intervals.icu.'}
    </p>
  {/if}
</div>
