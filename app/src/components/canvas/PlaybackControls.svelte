<script>
  import { formatTime, TOOLTIP_DELAY } from '@/lib/utils.js'
  import { Play, Pause, SkipBack, SkipForward } from 'lucide-svelte'
  import Tooltip from '@/components/ui/Tooltip.svelte'
  import {
    clampTrim,
    computeTrimDrag,
    isTrimKey,
    resolveTrimHandle,
    trimFromKey,
  } from '@/lib/trimDragMath.js'

  let {
    playhead = $bindable(0),
    start = 0, // overlay window start (sceneStart)
    end = 1, // overlay window end (sceneEnd)
    playing = $bindable(false),
    buffered = [], // array of seconds that are ready in cache
    // Time-lapse output length in seconds. When set, the readout shows the
    // exported clip's time (the whole window compressed into this many seconds)
    // instead of ride-time, so the preview matches the export.
    outputDuration = null,
    onseek,
    distanceInfo = null, // { total_m, overlay_start_m, overlay_end_m }
    customDistanceM = null, // current custom reference point in metres
    oncustomdistancechange,
    customTimeS = null, // current custom time reference point in overlay-relative seconds
    oncustomtimechange,
    markerDistanceM = null, // selected course marker position in metres
    markerStyle = 'checkered',
    markerColor = '#ef4444',
    onmarkerdistancechange,
    // Race window for lap counting: { start, end } in ride seconds, or null
    // when no lap-metric element is selected. Rendered as a second playback
    // bar with two handles: race start (green) and race finish (checkered).
    lapGate = null,
    onlapgatechange,
    // Full activity timeline duration in seconds for overlay trim brackets
    timelineDuration = 0,
    ontrimchange,
    onbegintrim,
    onendtrim,
  } = $props()

  // Scrubbing is bounded to the overlay render window (start to end).
  // The broader activity context and overlay window are visualized on the
  // activity trim track above the scrub bar, as well as in the LeftSidebar
  // and VideoAlignmentBar.
  function seek(s) {
    playhead = Math.max(start, Math.min(s, end))
    onseek?.(playhead)
  }

  function stepBack() {
    seek(Math.max(start, Math.floor(playhead) - 1))
  }
  function stepForward() {
    seek(Math.min(end, Math.floor(playhead) + 1))
  }

  function onDistanceScrub(e) {
    oncustomdistancechange?.(parseFloat(e.target.value))
  }

  function onTimeScrub(e) {
    oncustomtimechange?.(parseFloat(e.target.value))
  }

  function onMarkerScrub(e) {
    onmarkerdistancechange?.(parseFloat(e.target.value))
  }

  // Race handles clamp against each other (start stays before finish) and
  // scrub the preview to the dragged moment so the user can see themselves
  // cross the line while positioning.
  function onLapStartScrub(e) {
    const v = Math.min(parseFloat(e.target.value), (lapGate?.end ?? end) - 1)
    onlapgatechange?.('start', v)
    seek(v)
  }

  function onLapEndScrub(e) {
    const v = Math.max(
      parseFloat(e.target.value),
      (lapGate?.start ?? start) + 1,
    )
    onlapgatechange?.('end', v)
    seek(v)
  }

  let lapStartPct = $derived(
    lapGate && duration > 0 ? ((lapGate.start - start) / duration) * 100 : 0,
  )
  let lapEndPct = $derived(
    lapGate && duration > 0 ? ((lapGate.end - start) / duration) * 100 : 100,
  )

  let duration = $derived(end - start)

  // Timecode readout. On a time-lapse, map the ride-time playhead onto the
  // exported clip's timeline (0 → outputDuration) so it reads e.g. 0:03 / 0:05.
  let readoutTotal = $derived(outputDuration ?? duration)
  let readoutCurrent = $derived(
    outputDuration != null && duration > 0
      ? ((playhead - start) / duration) * outputDuration
      : playhead - start,
  )

  // ── Visual smoothing for the scrub thumb ────────────────────────────────
  // During playback the upstream `playhead` updates in coarse hops:
  // ~4 Hz when the video is master (HTML5 `timeupdate` is sparse), and
  // ~60 Hz otherwise. The frame cache + prefetch want truth-driven
  // `playhead`, but the slider thumb feels jumpy without between-update
  // interpolation. `smoothPlayhead` advances at vsync, clamped to a small
  // window around truth so it never runs ahead during a stall or lags
  // behind during a scrub.
  let smoothPlayhead = $state(playhead)
  $effect(() => {
    if (!playing) {
      smoothPlayhead = playhead
      return
    }
    let lastTick = performance.now()
    let raf = requestAnimationFrame(function step(now) {
      const dt = (now - lastTick) / 1000
      lastTick = now
      let next = smoothPlayhead + dt
      // Snap to truth on big jumps (user scrubbed mid-play).
      if (Math.abs(playhead - next) > 1.0) next = playhead
      // Cap how far ahead/behind of truth the display can wander, so a
      // video stall or burst doesn't desync the visual from the audio.
      next = Math.min(next, playhead + 0.3)
      next = Math.max(next, playhead - 0.5)
      // Don't visually overshoot the end of the overlay window.
      if (next > end) next = end
      smoothPlayhead = next
      raf = requestAnimationFrame(step)
    })
    return () => cancelAnimationFrame(raf)
  })

  let pct = $derived(
    duration > 0 ? ((smoothPlayhead - start) / duration) * 100 : 0,
  )

  // Distance bar derived values. The bar spans the overlay window's
  // distance range — overlay_start_m on the left, overlay_end_m on the
  // right. Visualizing the broader activity context isn't useful here; we
  // only set reference points that the value element renders inside the
  // overlay.
  // Reference-bar bounds. The thumb position itself is driven natively by the
  // input's value/min/max; these only feed the min/max attributes below.
  let distOverlayStart = $derived(distanceInfo?.overlay_start_m ?? 0)
  let distOverlayEnd = $derived(distanceInfo?.overlay_end_m ?? 1)
  let markerShapeClass = $derived(
    markerStyle === 'circle'
      ? 'marker-circle'
      : markerStyle === 'rectangle'
        ? 'marker-rectangle'
        : 'marker-checkered',
  )
  let markerCss = $derived(`--cm-thumb: ${markerColor || '#ef4444'}`)

  // ── Overlay trim handles (brackets) ────────────────────────────────────
  let trimTrackEl = $state(null)
  let trimDrag = $state(null)

  let trimTotal = $derived(Math.max(0.0001, timelineDuration ?? 0))
  let trimStartPct = $derived(
    timelineDuration > 0
      ? Math.max(0, Math.min(100, (start / trimTotal) * 100))
      : 0,
  )
  let trimEndPct = $derived(
    timelineDuration > 0
      ? Math.max(0, Math.min(100, (end / trimTotal) * 100))
      : 100,
  )
  let trimWindowWidthPct = $derived(Math.max(0, trimEndPct - trimStartPct))
  let trimPlayheadPct = $derived(
    timelineDuration > 0
      ? Math.max(0, Math.min(100, (smoothPlayhead / trimTotal) * 100))
      : 0,
  )

  let hoveredTrimHandle = $state(null)

  function updateHoveredTrimHandle(clientX) {
    if (!trimTrackEl || trimDrag) return
    const rect = trimTrackEl.getBoundingClientRect()
    hoveredTrimHandle = resolveTrimHandle({
      handle: null,
      clientX,
      trackRect: rect,
      start,
      end,
      total: timelineDuration,
    })
  }

  function beginTrimDrag(handle, e) {
    if (!trimTrackEl) return
    e.preventDefault()
    trimTrackEl.setPointerCapture(e.pointerId)
    onbegintrim?.()
    const rect = trimTrackEl.getBoundingClientRect()
    const activeHandle = resolveTrimHandle({
      handle,
      clientX: e.clientX,
      trackRect: rect,
      start,
      end,
      total: timelineDuration,
    })
    const initial = activeHandle === 'start' ? start : end
    trimDrag = {
      handle: activeHandle,
      pointerId: e.pointerId,
      startX: e.clientX,
      initial,
      lastValue: initial,
    }
  }

  function onTrimPointerMove(e) {
    if (!trimDrag || e.pointerId !== trimDrag.pointerId) return
    const res = computeTrimDrag({
      handle: trimDrag.handle,
      initial: trimDrag.initial,
      startX: trimDrag.startX,
      clientX: e.clientX,
      trackWidth: trimTrackEl?.offsetWidth,
      total: timelineDuration,
      currentStart: start,
      currentEnd: end,
    })
    if (res.value === trimDrag.lastValue) return
    trimDrag.lastValue = res.value
    ontrimchange?.(res.field, res.value)
    seekToTrimEdge(res.value)
  }

  // Follow the dragged edge with the preview. `seek` clamps to the start/end
  // props, which still hold the pre-change window until the parent re-renders,
  // so widening the window would leave the playhead one step behind.
  // `res.value` is already inside the new window by construction.
  function seekToTrimEdge(value) {
    playhead = value
    onseek?.(value)
  }

  let isTrimKeyBatch = false
  function onTrimHandleKeydown(handle, e) {
    const res = trimFromKey({
      key: e.key,
      shiftKey: e.shiftKey,
      handle,
      start,
      end,
      total: timelineDuration,
    })
    if (!res) return
    e.preventDefault()
    if (!isTrimKeyBatch) {
      isTrimKeyBatch = true
      onbegintrim?.()
    }
    ontrimchange?.(res.field, res.value)
    seekToTrimEdge(res.value)
  }

  function onTrimHandleKeyup(e) {
    if (e?.key && !isTrimKey(e.key)) return
    if (isTrimKeyBatch) {
      isTrimKeyBatch = false
      onendtrim?.()
    }
  }

  function endTrimDrag(e) {
    if (!trimDrag) return
    if (trimTrackEl?.hasPointerCapture(e.pointerId)) {
      trimTrackEl.releasePointerCapture(e.pointerId)
    }
    onendtrim?.()
    trimDrag = null
  }

  // ── Editor timeline ────────────────────────────────────────────────────
  // The main track is a zoomed view of the overlay window with a little ride
  // on either side: a time ruler, the overlay as a clip block (drag its edges
  // to trim), and a playhead line. The thin strip above it is the whole-ride
  // overview, for big moves across a long activity.
  const TICK_STEPS = [
    1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200,
  ]
  const MAX_TICKS = 8

  let timelineEl = $state(null)
  let scrubPointerId = $state(null)
  // While a clip edge is dragged the axis stays put, so the edge tracks the
  // pointer instead of the view re-zooming under it.
  let frozenAxis = $state(null)
  let clipDrag = $state(null)

  let axisPad = $derived(Math.max(1, duration * 0.15))
  let liveAxis = $derived.by(() => {
    const total = Math.max(timelineDuration ?? 0, end)
    const a0 = Math.max(0, start - axisPad)
    const a1 = Math.max(a0 + 1, Math.min(total, end + axisPad))
    return { a0, a1 }
  })
  let axis = $derived(frozenAxis ?? liveAxis)
  let axisSpan = $derived(Math.max(0.0001, axis.a1 - axis.a0))

  function axisPct(t) {
    return ((t - axis.a0) / axisSpan) * 100
  }

  let clipLeftPct = $derived(Math.max(0, Math.min(100, axisPct(start))))
  let clipRightPct = $derived(Math.max(0, Math.min(100, axisPct(end))))
  let clipWidthPct = $derived(Math.max(0, clipRightPct - clipLeftPct))
  let playheadAxisPct = $derived(
    Math.max(0, Math.min(100, axisPct(smoothPlayhead))),
  )
  let canTrim = $derived(timelineDuration > 0)
  let hasReferenceBars = $derived(
    (distanceInfo && (customDistanceM !== null || markerDistanceM !== null)) ||
      customTimeS !== null ||
      !!lapGate,
  )

  let ticks = $derived.by(() => {
    const step =
      TICK_STEPS.find((s) => axisSpan / s <= MAX_TICKS) ??
      TICK_STEPS[TICK_STEPS.length - 1]
    const out = []
    for (let t = Math.ceil(axis.a0 / step) * step; t <= axis.a1; t += step) {
      out.push({ t, pct: axisPct(t) })
      if (out.length > 50) break
    }
    return out
  })

  function timeAtClientX(clientX) {
    const rect = timelineEl?.getBoundingClientRect()
    if (!rect || rect.width <= 0) return playhead
    return axis.a0 + ((clientX - rect.left) / rect.width) * axisSpan
  }

  function onTimelinePointerDown(e) {
    if (e.button !== 0 || !timelineEl) return
    e.preventDefault()
    timelineEl.focus()
    timelineEl.setPointerCapture(e.pointerId)
    scrubPointerId = e.pointerId
    seek(timeAtClientX(e.clientX))
  }

  function beginClipTrim(handle, e) {
    if (e.button !== 0 || !timelineEl) return
    e.preventDefault()
    e.stopPropagation()
    timelineEl.setPointerCapture(e.pointerId)
    frozenAxis = { ...axis }
    onbegintrim?.()
    const initial = handle === 'start' ? start : end
    clipDrag = {
      handle,
      pointerId: e.pointerId,
      startX: e.clientX,
      initial,
      lastValue: initial,
    }
  }

  function onTimelinePointerMove(e) {
    if (clipDrag && e.pointerId === clipDrag.pointerId) {
      const w = timelineEl?.offsetWidth || 1
      const next = Math.round(
        clipDrag.initial + ((e.clientX - clipDrag.startX) / w) * axisSpan,
      )
      const res = clampTrim(clipDrag.handle, next, start, end, trimTotal)
      if (res.value === clipDrag.lastValue) return
      clipDrag.lastValue = res.value
      ontrimchange?.(res.field, res.value)
      seekToTrimEdge(res.value)
      return
    }
    if (scrubPointerId !== null && e.pointerId === scrubPointerId) {
      seek(timeAtClientX(e.clientX))
    }
  }

  function endTimelinePointer(e) {
    if (timelineEl?.hasPointerCapture(e.pointerId)) {
      timelineEl.releasePointerCapture(e.pointerId)
    }
    if (clipDrag && e.pointerId === clipDrag.pointerId) {
      onendtrim?.()
      clipDrag = null
      frozenAxis = null
    }
    if (e.pointerId === scrubPointerId) scrubPointerId = null
  }

  function onTimelineKeydown(e) {
    const step = e.shiftKey ? 10 : 1
    if (e.key === 'ArrowLeft' || e.key === 'ArrowDown') seek(playhead - step)
    else if (e.key === 'ArrowRight' || e.key === 'ArrowUp')
      seek(playhead + step)
    else if (e.key === 'Home') seek(start)
    else if (e.key === 'End') seek(end)
    else return
    e.preventDefault()
  }
</script>

<div class="flex flex-col gap-2.5 px-4 pt-2.5 pb-3 border-t border-white/[0.06]">
  <!-- Ride overview: the whole activity, with the overlay window bracketed.
       Drag a bracket for big moves across a long ride. -->
  {#if timelineDuration > 0}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      bind:this={trimTrackEl}
      class="relative h-3.5 select-none"
      onpointermove={(e) => {
        onTrimPointerMove(e)
        updateHoveredTrimHandle(e.clientX)
      }}
      onpointerleave={() => {
        hoveredTrimHandle = null
      }}
      onpointerup={endTrimDrag}
      onpointercancel={endTrimDrag}
      title="Overlay trim range: {formatTime(start)} → {formatTime(
        end,
      )} ({formatTime(timelineDuration)} total)"
    >
      <div
        class="absolute inset-x-0 top-[6px] h-[2px] rounded-full bg-[#2a2a2a]"
      ></div>
      <div
        class="absolute top-[5px] h-1 rounded-[2px] bg-white/25"
        style="left: {trimStartPct}%; width: {trimWindowWidthPct}%"
      ></div>
      <div
        class="absolute top-[4px] -translate-x-1/2 w-[2px] h-1.5 rounded-[1px] bg-primary pointer-events-none"
        style="left: {trimPlayheadPct}%"
      ></div>
      <button
        type="button"
        role="slider"
        aria-label="Overlay start"
        aria-valuemin={0}
        aria-valuemax={end - 1}
        aria-valuenow={start}
        aria-valuetext={formatTime(start)}
        onpointerdown={(e) => beginTrimDrag('start', e)}
        onkeydown={(e) => onTrimHandleKeydown('start', e)}
        onkeyup={onTrimHandleKeyup}
        onblur={onTrimHandleKeyup}
        class="group absolute top-0 -translate-x-1/2 h-3.5 w-3 flex items-center justify-center cursor-ew-resize focus:outline-none {trimDrag?.handle ===
        'start'
          ? 'z-30'
          : hoveredTrimHandle === 'start'
            ? 'z-20'
            : 'z-10'}"
        style="left: {trimStartPct}%"
        title="Overlay start: {formatTime(start)}"
      >
        <span
          class="h-3.5 w-[3px] rounded-[2px] bg-zinc-100 transition-transform duration-[80ms] group-hover:scale-y-125 group-focus-visible:ring-1 group-focus-visible:ring-primary"
        ></span>
      </button>
      <button
        type="button"
        role="slider"
        aria-label="Overlay end"
        aria-valuemin={start + 1}
        aria-valuemax={timelineDuration}
        aria-valuenow={end}
        aria-valuetext={formatTime(end)}
        onpointerdown={(e) => beginTrimDrag('end', e)}
        onkeydown={(e) => onTrimHandleKeydown('end', e)}
        onkeyup={onTrimHandleKeyup}
        onblur={onTrimHandleKeyup}
        class="group absolute top-0 -translate-x-1/2 h-3.5 w-3 flex items-center justify-center cursor-ew-resize focus:outline-none {trimDrag?.handle ===
        'end'
          ? 'z-30'
          : hoveredTrimHandle === 'end'
            ? 'z-20'
            : 'z-10'}"
        style="left: {trimEndPct}%"
        title="Overlay end: {formatTime(end)}"
      >
        <span
          class="h-3.5 w-[3px] rounded-[2px] bg-zinc-100 transition-transform duration-[80ms] group-hover:scale-y-125 group-focus-visible:ring-1 group-focus-visible:ring-primary"
        ></span>
      </button>
    </div>
  {/if}

  <!-- Timeline: ruler, the overlay as a clip block, playhead. Click or drag
       anywhere to scrub (clamped to the overlay); drag the clip's edges to
       trim. Arrow keys step 1 s (Shift: 10 s). -->
  <div
    bind:this={timelineEl}
    class="relative h-12 select-none cursor-pointer overflow-hidden rounded-[4px] focus:outline-none focus-visible:ring-1 focus-visible:ring-primary/60"
    role="slider"
    tabindex="0"
    aria-label="Playhead"
    aria-valuemin={start}
    aria-valuemax={end}
    aria-valuenow={playhead}
    aria-valuetext={formatTime(readoutCurrent)}
    onpointerdown={onTimelinePointerDown}
    onpointermove={onTimelinePointerMove}
    onpointerup={endTimelinePointer}
    onpointercancel={endTimelinePointer}
    onkeydown={onTimelineKeydown}
  >
    <!-- Ruler -->
    {#each ticks as tick (tick.t)}
      <div
        class="absolute top-0 h-4 border-l border-[#3a3a3a] pl-1 font-mono text-[10px] leading-[10px] text-zinc-500 pointer-events-none"
        style="left: {tick.pct}%"
      >
        {formatTime(tick.t)}
      </div>
    {/each}

    <!-- Ride lane: the activity around the overlay -->
    <div
      class="absolute inset-x-0 top-5 h-7 rounded-[4px] bg-[#181818] pointer-events-none"
    ></div>

    <!-- Overlay clip -->
    <div
      class="absolute top-5 h-7 rounded-[4px] border border-primary/55 bg-primary/[0.12] overflow-hidden pointer-events-none"
      style="left: {clipLeftPct}%; width: {clipWidthPct}%"
    >
      <div
        class="absolute inset-y-0 left-0 bg-primary/[0.22]"
        style="width: {pct}%"
      ></div>
      {#each buffered as s (s)}
        <div
          class="absolute bottom-0 h-[3px] w-[2px] bg-white/25"
          style={`left: ${duration > 0 ? ((s - start) / duration) * 100 : 0}%`}
        ></div>
      {/each}
      <div
        class="absolute inset-y-0 left-3.5 right-3.5 flex items-center truncate text-[11px] font-medium text-zinc-200"
      >
        Overlay · {formatTime(duration)}
      </div>
    </div>

    <!-- Clip edges: drag to trim -->
    {#if canTrim}
      <button
        type="button"
        tabindex="-1"
        aria-hidden="true"
        onpointerdown={(e) => beginClipTrim('start', e)}
        class="group absolute top-5 h-7 w-3 flex items-center justify-center cursor-ew-resize focus:outline-none"
        style="left: {clipLeftPct}%"
        title="Drag to move the overlay start ({formatTime(start)})"
      >
        <span
          class="h-3 w-[3px] rounded-[2px] bg-white/80 transition-colors duration-[80ms] group-hover:bg-white"
        ></span>
      </button>
      <button
        type="button"
        tabindex="-1"
        aria-hidden="true"
        onpointerdown={(e) => beginClipTrim('end', e)}
        class="group absolute top-5 h-7 w-3 -translate-x-full flex items-center justify-center cursor-ew-resize focus:outline-none"
        style="left: {clipRightPct}%"
        title="Drag to move the overlay end ({formatTime(end)})"
      >
        <span
          class="h-3 w-[3px] rounded-[2px] bg-white/80 transition-colors duration-[80ms] group-hover:bg-white"
        ></span>
      </button>
    {/if}

    <!-- Playhead -->
    <div
      class="absolute top-3 -translate-x-1/2 w-2.5 h-2 rounded-[2px] bg-zinc-50 pointer-events-none"
      style="left: {playheadAxisPct}%"
    ></div>
    <div
      class="absolute top-[18px] bottom-0 -translate-x-1/2 w-[2px] bg-zinc-50 pointer-events-none"
      style="left: {playheadAxisPct}%"
    ></div>
  </div>

  <!-- Reference bars below span the overlay window, so they line up under
       the clip block above. -->
  {#if hasReferenceBars}
  <div
    class="flex flex-col gap-2"
    style="margin-left: {clipLeftPct}%; width: {clipWidthPct}%"
  >
    <!-- Distance reference bar — visible only when a distance element with reference='until_custom' is selected.
         Bar spans the overlay window's distance range; the whole bar IS the overlay. -->
    {#if distanceInfo && customDistanceM !== null}
      <div class="relative h-5 flex items-center">
        <div class="relative w-full h-full flex items-center">
          <div
            class="absolute inset-x-0 h-1 rounded-full bg-[var(--panel3)]"
          ></div>
          <input
            type="range"
            min={distOverlayStart}
            max={distOverlayEnd}
            step={10}
            value={customDistanceM}
            oninput={onDistanceScrub}
            style="--cm-thumb: #f59e0b"
            class="cm-slider absolute inset-x-0 h-full w-full"
            title="Custom distance reference: {customDistanceM >= 1000
              ? (customDistanceM / 1000).toFixed(1) + ' km'
              : Math.round(customDistanceM) + ' m'}"
          />
        </div>
      </div>
    {/if}

    <!-- Time reference bar — visible when a time element with reference='until_custom'/'since_custom' is selected.
         Bar spans 0 → overlay duration in seconds. -->
    {#if customTimeS !== null}
      <div class="relative h-5 flex items-center">
        <div class="relative w-full h-full flex items-center">
          <div
            class="absolute inset-x-0 h-1 rounded-full bg-[var(--panel3)]"
          ></div>
          <input
            type="range"
            min={0}
            max={duration}
            step={1}
            value={customTimeS}
            oninput={onTimeScrub}
            style="--cm-thumb: #10b981"
            class="cm-slider absolute inset-x-0 h-full w-full"
            title="Custom time reference: {formatTime(customTimeS)}"
          />
        </div>
      </div>
    {/if}

    <!-- Race bar — visible when a lap-metric element is selected. Two handles
         on one track: race start (green, defines the start/finish line's
         position) and race finish (checkered). The inputs are stacked with
         pointer-events routed to the thumbs only, so each handle drags
         independently; dragging also scrubs the preview to that moment. -->
    {#if lapGate}
      <div class="relative h-5 flex items-center">
        <div class="relative w-full h-full flex items-center">
          <div
            class="absolute inset-x-0 h-1 rounded-full bg-[var(--panel3)]"
          ></div>
          <!-- Race window highlight between the handles -->
          <div
            class="absolute h-1 rounded-full bg-emerald-500/25"
            style="left: {Math.max(
              0,
              Math.min(lapStartPct, 100),
            )}%; width: {Math.max(
              0,
              Math.min(lapEndPct, 100) - Math.max(0, Math.min(lapStartPct, 100)),
            )}%"
          ></div>
          <input
            type="range"
            min={start}
            max={end}
            step={0.1}
            value={Math.max(start, Math.min(lapGate.start, end))}
            oninput={onLapStartScrub}
            style="--cm-thumb: #22c55e"
            class="cm-slider lap-handle absolute inset-x-0 h-full w-full"
            title="Race start: {formatTime(
              lapGate.start - start,
            )} — drag to the moment you first cross the line"
            aria-label="Race start"
          />
          <input
            type="range"
            min={start}
            max={end}
            step={0.1}
            value={Math.max(start, Math.min(lapGate.end, end))}
            oninput={onLapEndScrub}
            class="cm-slider lap-handle marker-checkered absolute inset-x-0 h-full w-full"
            title="Race finish: {formatTime(
              lapGate.end - start,
            )} — drag to the final crossing"
            aria-label="Race finish"
          />
        </div>
      </div>
    {/if}

    <!-- Course marker bar — visible when editing a selected map marker.
         Same axis as the distance bar. -->
    {#if distanceInfo && markerDistanceM !== null}
      <div class="relative h-5 flex items-center">
        <div class="relative w-full h-full flex items-center">
          <div
            class="absolute inset-x-0 h-1 rounded-full bg-[var(--panel3)]"
          ></div>
          <input
            type="range"
            min={distOverlayStart}
            max={distOverlayEnd}
            step={10}
            value={markerDistanceM}
            oninput={onMarkerScrub}
            style={markerCss}
            class="cm-slider {markerShapeClass} absolute inset-x-0 h-full w-full"
            title="Course marker: {markerDistanceM >= 1000
              ? (markerDistanceM / 1000).toFixed(1) + ' km'
              : Math.round(markerDistanceM) + ' m'}"
          />
        </div>
      </div>
    {/if}
  </div>
  {/if}

  <!-- Controls row -->
  <div class="flex items-center justify-between">
    <div class="flex items-center gap-1">
      <button
        onclick={() => (playing = !playing)}
        class="flex h-8 w-8 shrink-0 cursor-pointer items-center justify-center rounded-[8px] bg-[var(--panel2)] text-zinc-50 transition-colors duration-[80ms] hover:bg-[var(--panel3)] active:scale-95"
        aria-label={playing ? 'Pause' : 'Play'}
      >
        {#if playing}
          <Pause size={14} fill="currentColor" strokeWidth={0} />
        {:else}
          <Play
            size={14}
            fill="currentColor"
            strokeWidth={0}
            class="translate-x-[1px]"
          />
        {/if}
      </button>

      <Tooltip content="−1 second" side="top" delay={TOOLTIP_DELAY}>
        <button
          onclick={stepBack}
          class="flex h-7 w-7 cursor-pointer items-center justify-center rounded-[6px] text-zinc-400 transition-colors duration-[80ms] hover:bg-[var(--panel2)] hover:text-zinc-100 active:scale-90"
          aria-label="Step back 1 second"
        >
          <SkipBack size={13} />
        </button>
      </Tooltip>

      <Tooltip content="+1 second" side="top" delay={TOOLTIP_DELAY}>
        <button
          onclick={stepForward}
          class="flex h-7 w-7 cursor-pointer items-center justify-center rounded-[6px] text-zinc-400 transition-colors duration-[80ms] hover:bg-[var(--panel2)] hover:text-zinc-100 active:scale-90"
          aria-label="Step forward 1 second"
        >
          <SkipForward size={13} />
        </button>
      </Tooltip>

      <span
        class="ml-2.5 font-mono text-[13px] font-medium text-zinc-50 tabular-nums"
      >
        {formatTime(readoutCurrent)}
        <span class="font-normal text-[var(--dim)]"
          >/ {formatTime(readoutTotal)}</span
        >
      </span>
    </div>

    {#if timelineDuration > 0}
      <span class="font-mono text-[11px] text-[var(--dim)] tabular-nums">
        Ride {formatTime(timelineDuration)}
      </span>
    {/if}
  </div>
</div>
<style>
  /* Course-marker thumb shape variants. These ride on top of the shared
     `.cm-slider` grip (global index.css) and only override its shape so the
     thumb previews the actual on-screen marker style. Color and border come
     from the shared grip via `--cm-thumb`. The Svelte scope class raises
     specificity above the global single-class rule, so these win. */
  .marker-circle::-webkit-slider-thumb {
    width: 14px;
    height: 14px;
    margin-top: -6px;
    border-radius: 50%;
  }
  .marker-checkered::-webkit-slider-thumb {
    width: 16px;
    height: 12px;
    margin-top: -5px;
    border-radius: 2px;
    background-color: #fff;
    background-image:
      linear-gradient(45deg, #111 25%, transparent 25%),
      linear-gradient(-45deg, #111 25%, transparent 25%),
      linear-gradient(45deg, transparent 75%, #111 75%),
      linear-gradient(-45deg, transparent 75%, #111 75%);
    background-size: 8px 8px;
    background-position:
      0 0,
      0 4px,
      4px -4px,
      -4px 0;
  }
  .marker-rectangle::-webkit-slider-thumb {
    width: 16px;
    height: 12px;
    margin-top: -5px;
    border-radius: 2px;
  }

  /* Dual-handle race bar: two range inputs share one track, so the inputs
     themselves must not swallow pointer events — only their thumbs do.
     Otherwise the top input would capture every click on the bar. */
  .lap-handle {
    pointer-events: none;
  }
  .lap-handle::-webkit-slider-thumb {
    pointer-events: auto;
  }
</style>
