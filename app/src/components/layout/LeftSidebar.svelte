<script>
  import { getContext } from 'svelte'
  import ElementList from '../panels/ElementList.svelte'
  import StyleSection from './StyleSection.svelte'
  import TimelineSection from './TimelineSection.svelte'

  const app = getContext('app')
</script>

<!-- The overlay as a whole, broadest first: when it runs, how it looks, what's
     on it. See "Where a setting goes" in DESIGN.md before adding to it. -->
<aside
  class="w-[284px] shrink-0 flex flex-col bg-[var(--panel)] rounded-[10px] overflow-hidden"
>
  {#if app.config?.scene}
    <!-- Scrolls before it squeezes the element list, which keeps a floor of
         its own however many colors a template defines. -->
    <div class="min-h-0 overflow-y-auto">
      {#if app.hasActivity}
        <TimelineSection />
      {/if}
      <StyleSection />
    </div>
  {/if}

  <div
    class="min-h-[240px] flex-[1_0_240px] flex flex-col border-t border-white/[0.06]"
  >
    <ElementList />
  </div>
</aside>
