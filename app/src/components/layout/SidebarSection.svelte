<script>
  import { ChevronDown } from 'lucide-svelte'

  let {
    // Stable key the open/closed choice is remembered under.
    id,
    title,
    // Rendered beside the title while collapsed, so closing a section hides
    // its controls without hiding what they're set to.
    summary,
    children,
  } = $props()

  let storageKey = $derived(`sidebar.${id}.collapsed`)
  // Writable $derived: seeded from storage, then owned by the toggle.
  let collapsed = $derived(localStorage.getItem(storageKey) === 'true')

  function toggle() {
    collapsed = !collapsed
    localStorage.setItem(storageKey, String(collapsed))
  }
</script>

<section class="border-white/[0.06] not-last:border-b">
  <button
    type="button"
    onclick={toggle}
    aria-expanded={!collapsed}
    class="w-full flex items-center gap-3 px-4 py-3 cursor-pointer group
           focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-ring"
  >
    <span
      class="text-[10px] font-semibold uppercase tracking-wider text-zinc-500 group-hover:text-zinc-400 transition-colors duration-[150ms]"
    >
      {title}
    </span>
    <span
      class="ml-auto min-w-0 flex items-center gap-2 text-[11px] text-[var(--dim)]"
    >
      {#if collapsed}
        {@render summary?.()}
      {/if}
    </span>
    <ChevronDown
      size={12}
      class="shrink-0 text-zinc-600 group-hover:text-zinc-400 transition-[rotate,color] duration-[150ms] {collapsed
        ? '-rotate-90'
        : ''}"
    />
  </button>

  {#if !collapsed}
    <div class="px-4 pb-4 space-y-3">
      {@render children?.()}
    </div>
  {/if}
</section>
