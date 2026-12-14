<script>
  /**
   * The reference video as a lane on the playback timeline, on the same axis
   * as the overlay clip above it. Drag the band to adjust the video's offset.
   *
   * The band is positioned by the shared `videoStartOnAxis()` helper: with
   * both timestamps present this is real wall-clock alignment; otherwise the
   * offset alone places it.
   *
   * The video belongs to a moment in the ride, so moving the overlay range
   * never re-syncs it. When it ends up out of view, a button offers to bring
   * it back.
   */
  import { getContext } from 'svelte'
  import { formatTime } from '@/lib/utils.js'
  import { clamp } from '@/lib/trimDragMath.js'
  import {
    videoStartOnAxis,
    offsetForVideoStart,
  } from '@/lib/videoAlignment.js'

  let {
    axis, // visible time span, { a0, a1 } in ride seconds
    start = 0, // overlay window start
  } = $props()

  const app = getContext('app')

  let laneEl = $state(null)
  let drag = $state(null)

  let video = $derived(app.video)
  let videoDuration = $derived(video?.duration ?? 0)
  let videoStart = $derived(videoStartOnAxis(app.gpxStartTime, video))
  let videoEnd = $derived(videoStart + videoDuration)
  let span = $derived(Math.max(0.0001, axis.a1 - axis.a0))

  let leftPct = $derived(clamp(((videoStart - axis.a0) / span) * 100, 0, 100))
  let rightPct = $derived(clamp(((videoEnd - axis.a0) / span) * 100, 0, 100))
  let inView = $derived(videoEnd > axis.a0 && videoStart < axis.a1)

  function moveVideoTo(sec) {
    app.setVideoOffset(offsetForVideoStart(app.gpxStartTime, video, sec))
  }

  function beginDrag(e) {
    if (e.button !== 0 || !laneEl) return
    e.preventDefault()
    e.stopPropagation()
    laneEl.setPointerCapture(e.pointerId)
    drag = {
      pointerId: e.pointerId,
      startX: e.clientX,
      initial: videoStart,
    }
  }

  function onPointerMove(e) {
    if (!drag || e.pointerId !== drag.pointerId) return
    const w = laneEl?.offsetWidth || 1
    const next = drag.initial + ((e.clientX - drag.startX) / w) * span
    // Keep a piece of the band in view so it can always be grabbed again.
    const keep = Math.min(videoDuration, span * 0.05)
    moveVideoTo(clamp(next, axis.a0 + keep - videoDuration, axis.a1 - keep))
  }

  function endDrag(e) {
    if (!drag || e.pointerId !== drag.pointerId) return
    if (laneEl?.hasPointerCapture(e.pointerId)) {
      laneEl.releasePointerCapture(e.pointerId)
    }
    drag = null
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  bind:this={laneEl}
  class="absolute inset-x-0 top-[52px] h-5 rounded-[4px] bg-[#181818]"
  onpointermove={onPointerMove}
  onpointerup={endDrag}
  onpointercancel={endDrag}
>
  {#if inView}
    <button
      type="button"
      aria-label="Reference video. Drag to adjust its offset"
      title="Drag to line the video up with the ride"
      onpointerdown={beginDrag}
      class="absolute inset-y-0 min-w-1 overflow-hidden rounded-[4px] border border-sky-400/60 bg-sky-500/25 px-2 text-left text-[10px] font-medium text-sky-100 transition-colors duration-[80ms] hover:bg-sky-500/40 focus:outline-none focus-visible:ring-1 focus-visible:ring-sky-300 {drag
        ? 'cursor-grabbing'
        : 'cursor-grab'}"
      style="left: {leftPct}%; width: {rightPct - leftPct}%"
    >
      <span class="block truncate"
        >{videoStart < axis.a0 ? '‹ ' : ''}Video · {formatTime(
          videoDuration,
        )}{videoEnd > axis.a1 ? ' ›' : ''}</span
      >
    </button>
  {:else}
    <button
      type="button"
      onpointerdown={(e) => e.stopPropagation()}
      onclick={() => moveVideoTo(start)}
      title="Re-sync the video so it starts with the overlay"
      class="absolute inset-0 cursor-pointer truncate px-2 text-left text-[10px] text-zinc-400 transition-colors duration-[80ms] hover:text-zinc-100 focus:outline-none focus-visible:ring-1 focus-visible:ring-sky-300"
    >
      {videoEnd <= axis.a0 ? '‹ Video is earlier' : 'Video is later ›'} in the ride
      · <span class="text-sky-400">Move it here</span>
    </button>
  {/if}
</div>
