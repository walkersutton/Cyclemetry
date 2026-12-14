<script>
  import { getContext } from 'svelte'
  import SegmentedControl from '../ui/SegmentedControl.svelte'
  import SidebarRow from './SidebarRow.svelte'
  import SidebarSection from './SidebarSection.svelte'
  import {
    computeTrimDrag,
    isTrimKey,
    moveRange,
    setRangeBound,
    trimFromKey,
  } from '@/lib/trimDragMath.js'
  import { SCOPES } from '@/lib/scopes.js'

  const app = getContext('app')

  // h:mm:ss when >= 1 hour, m:ss otherwise. Always whole seconds — overlay
  // bounds are scene-second granularity, sub-second precision is noise.
  function secToTimecode(s) {
    const whole = Math.round(s)
    const h = Math.floor(whole / 3600)
    const m = Math.floor((whole % 3600) / 60)
    const sec = whole % 60
    const ss = String(sec).padStart(2, '0')
    if (h > 0) return `${h}:${String(m).padStart(2, '0')}:${ss}`
    return `${m}:${ss}`
  }

  // Accepts h:mm:ss, m:ss, or plain seconds. Always rounds to a whole
  // second to match secToTimecode's display granularity.
  function timecodeToSec(str) {
    str = str.trim()
    let raw = NaN
    if (/^\d+:\d{1,2}:\d{1,2}(?:\.\d+)?$/.test(str)) {
      const [h, m, s] = str.split(':').map(Number)
      raw = h * 3600 + m * 60 + s
    } else if (/^\d+:\d{1,2}(?:\.\d+)?$/.test(str)) {
      const [m, s] = str.split(':').map(Number)
      raw = m * 60 + s
    } else {
      const n = Number(str)
      raw = !isNaN(n) && n >= 0 ? n : NaN
    }
    return isNaN(raw) ? NaN : Math.round(raw)
  }

  // ── Time-lapse (compress the whole range into a short clip) ──────────────
  const TIMELAPSE_DEFAULT_SECS = 5

  let timelapseOn = $derived((app.config?.scene?.target_duration ?? 0) > 0)

  // Speed-up factor: how much faster than real time the clip plays.
  let timelapseSpeedup = $derived.by(() => {
    const s = app.config?.scene
    const td = s?.target_duration
    if (!(td > 0)) return null
    const start = s.start ?? 0
    const end = s.end ?? app.timelineDuration
    const win = end - start
    return win > 0 ? win / td : null
  })

  function toggleTimelapse(on) {
    app.updateScene({
      target_duration: on ? TIMELAPSE_DEFAULT_SECS : undefined,
    })
  }

  function setTargetDuration(v) {
    const n = Number(v)
    app.updateScene({
      target_duration: !isNaN(n) && n > 0 ? n : undefined,
    })
  }

  let timelineError = $derived.by(() => {
    const s = app.config?.scene
    if (!s) return null
    const start = s.start ?? 0
    const end = s.end ?? app.timelineDuration
    if (start >= end)
      return `Start must be before end (${secToTimecode(start)} ≥ ${secToTimecode(end)})`
    return null
  })

  // ── Mini GPX track (overlay-start / overlay-end handles) ────────────────
  let trackEl = $state(null)
  let drag = $state(null)

  function beginDrag(handle, e) {
    if (!trackEl) return
    e.preventDefault()
    e.stopPropagation()
    trackEl.setPointerCapture(e.pointerId)
    app.beginEditBatch()
    const initial = handle === 'start' ? rangeStart : rangeEnd
    drag = {
      handle,
      pointerId: e.pointerId,
      startX: e.clientX,
      initial,
      lastValue: initial,
    }
  }

  // Slide the whole range, carrying the playhead along so the preview shows
  // the same spot within the overlay.
  function moveRangeTo(nextStart) {
    const next = moveRange({
      start: rangeStart,
      end: rangeEnd,
      total: app.timelineDuration,
      nextStart,
    })
    const delta = next.start - rangeStart
    if (delta === 0) return
    app.updateScene(next)
    app.selectedSecond += delta
  }

  function beginMove(e) {
    if (e.button !== 0 || !trackEl) return
    e.preventDefault()
    e.stopPropagation()
    trackEl.setPointerCapture(e.pointerId)
    app.beginEditBatch()
    drag = {
      handle: 'move',
      pointerId: e.pointerId,
      startX: e.clientX,
      initial: rangeStart,
    }
  }

  // Pressing the empty part of the track brings the range there, and the same
  // press can keep dragging it. This is how a range too short to grab moves.
  function onTrackPointerDown(e) {
    if (e.button !== 0 || !trackEl || rangeEnd <= rangeStart) return
    const rect = trackEl.getBoundingClientRect()
    if (rect.width <= 0) return
    const t = ((e.clientX - rect.left) / rect.width) * app.timelineDuration
    app.beginEditBatch()
    moveRangeTo(t - (rangeEnd - rangeStart) / 2)
    beginMove(e)
  }

  function onRangeKeydown(e) {
    const step = e.shiftKey ? 10 : 1
    let next
    if (e.key === 'ArrowLeft' || e.key === 'ArrowDown') next = rangeStart - step
    else if (e.key === 'ArrowRight' || e.key === 'ArrowUp')
      next = rangeStart + step
    else if (e.key === 'Home') next = 0
    else if (e.key === 'End') next = app.timelineDuration
    else return
    e.preventDefault()
    if (!isSidebarKeyBatch) {
      isSidebarKeyBatch = true
      app.beginEditBatch()
    }
    moveRangeTo(next)
  }

  function onTrackPointerMove(e) {
    if (!drag || e.pointerId !== drag.pointerId) return
    if (drag.handle === 'move') {
      const w = trackEl?.offsetWidth || 1
      const dx = e.clientX - drag.startX
      moveRangeTo(drag.initial + (dx / w) * app.timelineDuration)
      return
    }
    const res = computeTrimDrag({
      handle: drag.handle,
      initial: drag.initial,
      startX: drag.startX,
      clientX: e.clientX,
      trackWidth: trackEl?.offsetWidth,
      total: app.timelineDuration,
      currentStart: app.config?.scene?.start ?? 0,
      currentEnd: app.config?.scene?.end ?? app.timelineDuration,
    })
    if (res.value === drag.lastValue) return
    drag.lastValue = res.value
    app.updateScene({ [res.field]: res.value })
  }

  let isSidebarKeyBatch = false
  function onSidebarHandleKeydown(handle, e) {
    const total = app.timelineDuration
    const start = app.config?.scene?.start ?? 0
    const end = app.config?.scene?.end ?? total

    const res = trimFromKey({
      key: e.key,
      shiftKey: e.shiftKey,
      handle,
      start,
      end,
      total,
    })
    if (!res) return
    e.preventDefault()
    if (!isSidebarKeyBatch) {
      isSidebarKeyBatch = true
      app.beginEditBatch()
    }
    app.updateScene({ [res.field]: res.value })
  }

  function onSidebarHandleKeyup(e) {
    if (e?.key && !isTrimKey(e.key)) return
    if (isSidebarKeyBatch) {
      isSidebarKeyBatch = false
      app.endEditBatch()
    }
  }

  function endTrackDrag(e) {
    if (!drag) return
    if (trackEl?.hasPointerCapture(e.pointerId)) {
      trackEl.releasePointerCapture(e.pointerId)
    }
    app.endEditBatch()
    drag = null
  }

  // ── Typed start / end ───────────────────────────────────────────────────
  let rangeStart = $derived(app.config?.scene?.start ?? 0)
  let rangeEnd = $derived(app.config?.scene?.end ?? app.timelineDuration)

  function setBound(field, seconds) {
    const next = setRangeBound({
      field,
      value: seconds,
      start: rangeStart,
      end: rangeEnd,
      total: app.timelineDuration,
    })
    app.updateScene(next)
    return next[field]
  }

  function onBoundKeydown(field, current, e) {
    if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return
    e.preventDefault()
    const next = setBound(field, current + (e.key === 'ArrowUp' ? 1 : -1))
    e.target.value = secToTimecode(next)
  }

  function onBoundChange(field, current, e) {
    const toEnd =
      field === 'end' && e.target.value.trim().toLowerCase() === 'end'
    const v = toEnd ? app.timelineDuration : timecodeToSec(e.target.value)
    e.target.value = secToTimecode(isNaN(v) ? current : setBound(field, v))
  }
</script>

<!-- WHEN: which part of the ride the overlay covers, and how it plays. -->
<SidebarSection id="timeline" title="Timeline">
  {#snippet summary()}
    <span class="truncate font-mono tabular-nums"
      >{secToTimecode(rangeStart)} → {secToTimecode(rangeEnd)}</span
    >
  {/snippet}

  <div class="space-y-1.5">
    <div class="flex items-baseline justify-between">
      <span class="text-[11px] text-zinc-500">Range</span>
      <button
        type="button"
        onclick={() => app.updateScene({ end: app.timelineDuration })}
        title="Set end to activity duration"
        class="cursor-pointer text-[11px] text-zinc-600 hover:text-zinc-300 transition-colors duration-[150ms] tabular-nums"
        >{secToTimecode(app.timelineDuration)} total</button
      >
    </div>

    <!-- Mini GPX track with overlay-start / overlay-end handles -->
    {#if app.timelineDuration > 0}
      {@const total = app.timelineDuration}
      {@const start = app.config.scene.start ?? 0}
      {@const end = app.config.scene.end ?? total}
      {@const startPct = (start / total) * 100}
      {@const endPct = (end / total) * 100}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        bind:this={trackEl}
        class="relative mx-[18px] h-5 select-none cursor-pointer"
        title="Click or drag to move the range"
        onpointerdown={onTrackPointerDown}
        onpointermove={onTrackPointerMove}
        onpointerup={endTrackDrag}
        onpointercancel={endTrackDrag}
      >
        <div
          class="absolute -inset-x-[18px] top-2 h-1 rounded-full bg-[var(--panel3)] pointer-events-none"
        ></div>
        <!-- The handles sit outside the range and the middle has a minimum
             width, so a short range on a long ride can still be moved or
             trimmed instead of the handles piling up on each other. -->
        <div
          class="absolute top-0 h-5 -translate-x-1/2"
          style="left: {(startPct + endPct) / 2}%; width: max({endPct -
            startPct}%, 12px)"
        >
          <button
            type="button"
            role="slider"
            aria-label="Overlay position"
            aria-valuemin={0}
            aria-valuemax={Math.max(0, total - (end - start))}
            aria-valuenow={start}
            aria-valuetext="{secToTimecode(start)} to {secToTimecode(end)}"
            title="Drag to move the range"
            onpointerdown={beginMove}
            onkeydown={onRangeKeydown}
            onkeyup={onSidebarHandleKeyup}
            onblur={onSidebarHandleKeyup}
            class="group absolute inset-0 focus:outline-none {drag?.handle ===
            'move'
              ? 'cursor-grabbing'
              : 'cursor-grab'}"
          >
            <span
              class="absolute inset-x-0 top-2 h-1 rounded-full bg-primary group-focus-visible:ring-1 group-focus-visible:ring-white"
            ></span>
          </button>
          <button
            type="button"
            role="slider"
            aria-label="Overlay start"
            aria-valuemin={0}
            aria-valuemax={end - 1}
            aria-valuenow={start}
            aria-valuetext={secToTimecode(start)}
            onpointerdown={(e) => beginDrag('start', e)}
            onkeydown={(e) => onSidebarHandleKeydown('start', e)}
            onkeyup={onSidebarHandleKeyup}
            onblur={onSidebarHandleKeyup}
            class="cm-grip absolute top-px right-full !cursor-ew-resize focus:outline-none focus-visible:ring-1 focus-visible:ring-white"
          ></button>
          <button
            type="button"
            role="slider"
            aria-label="Overlay end"
            aria-valuemin={start + 1}
            aria-valuemax={total}
            aria-valuenow={end}
            aria-valuetext={secToTimecode(end)}
            onpointerdown={(e) => beginDrag('end', e)}
            onkeydown={(e) => onSidebarHandleKeydown('end', e)}
            onkeyup={onSidebarHandleKeyup}
            onblur={onSidebarHandleKeyup}
            class="cm-grip absolute top-px left-full !cursor-ew-resize focus:outline-none focus-visible:ring-1 focus-visible:ring-white"
          ></button>
        </div>
      </div>
    {/if}

    <div class="flex gap-2 items-center">
      {@render boundInput('start', 'Overlay start time', rangeStart)}
      <span class="text-zinc-600 text-xs shrink-0">→</span>
      {@render boundInput('end', 'Overlay end time', rangeEnd)}
    </div>
    {#if timelineError}
      <p class="text-[11px] text-red-500">{timelineError}</p>
    {/if}
  </div>

  <!-- Default for every plot; one can override it in its own panel. -->
  <SidebarRow
    label="Plots show"
    title="What maps and charts draw when the range is trimmed"
  >
    <SegmentedControl
      ariaLabel="Plots show"
      value={app.plotWholeRide ? 'activity' : 'overlay'}
      options={SCOPES}
      onchange={(v) => (app.plotWholeRide = v === 'activity')}
    />
  </SidebarRow>

  <!-- Time-lapse sweeps the whole range into a short summary clip. -->
  <SidebarRow label="Speed">
    <SegmentedControl
      ariaLabel="Speed"
      value={timelapseOn ? 'timelapse' : 'realtime'}
      options={[
        { value: 'realtime', label: 'Real time' },
        { value: 'timelapse', label: 'Time-lapse' },
      ]}
      onchange={(v) => toggleTimelapse(v === 'timelapse')}
    />
  </SidebarRow>
  {#if timelapseOn}
    <SidebarRow label="Length">
      <div class="flex items-center gap-2">
        <input
          type="number"
          min="0.5"
          step="0.5"
          inputmode="decimal"
          aria-label="Time-lapse length in seconds"
          value={app.config.scene.target_duration}
          onchange={(e) => setTargetDuration(e.target.value)}
          class="h-7 w-16 rounded-[6px] border-0 bg-[var(--panel2)] px-2 text-xs
                 text-foreground font-mono focus:outline-none focus:ring-1 focus:ring-ring"
        />
        <span class="text-[11px] text-zinc-600 tabular-nums"
          >sec{#if timelapseSpeedup}&ensp;≈{Math.round(timelapseSpeedup)}× speed{/if}</span
        >
      </div>
    </SidebarRow>
    <p class="text-[10px] text-zinc-600">
      Stitched exports ignore this and play in real time.
    </p>
  {/if}
</SidebarSection>

{#snippet boundInput(field, label, current)}
  <input
    type="text"
    aria-label={label}
    value={secToTimecode(current)}
    placeholder={secToTimecode(field === 'start' ? 0 : app.timelineDuration)}
    onkeydown={(e) => onBoundKeydown(field, current, e)}
    onchange={(e) => onBoundChange(field, current, e)}
    class="h-7 w-full rounded-[6px] border bg-[var(--panel2)] px-2 text-xs text-foreground focus:outline-none focus:ring-1 focus:ring-ring font-mono
           {timelineError ? 'border-red-500' : 'border-transparent'}"
  />
{/snippet}
