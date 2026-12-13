<script>
  import { getContext } from 'svelte'
  import { Plus, X } from 'lucide-svelte'
  import OpacityControl from '../ui/OpacityControl.svelte'
  import Select from '../ui/Select.svelte'
  import SidebarRow from './SidebarRow.svelte'
  import SidebarSection from './SidebarSection.svelte'

  const app = getContext('app')

  let font = $derived(app.config?.scene?.font ?? 'Arial.ttf')
  let fontOptions = $derived(
    app.fonts.map((f) => ({
      value: f.value,
      label: f.label,
      group: f.source === 'system' ? 'System fonts' : 'Font files',
    })),
  )
  let fontLabel = $derived(
    fontOptions.find((f) => f.value === font)?.label ?? font,
  )

  // ── Named colors (scene.vars) ───────────────────────────────────────────
  let colors = $derived(Object.entries(app.config?.scene?.vars ?? {}))

  const setColors = (entries) =>
    app.updateScene({ vars: Object.fromEntries(entries) })

  function addColor() {
    const taken = new Set(colors.map(([name]) => name))
    let n = 1
    while (taken.has(`color${n}`)) n++
    setColors([...colors, [`color${n}`, '#ffffff']])
  }

  function setColor(name, value) {
    setColors(colors.map(([k, v]) => [k, k === name ? value : v]))
  }

  function renameColor(name, e) {
    const next = e.target.value.trim().replace(/\s+/g, '_')
    if (!next || next === name) {
      e.target.value = name
      return
    }
    setColors(colors.map(([k, v]) => [k === name ? next : k, v]))
  }

  function removeColor(name) {
    setColors(colors.filter(([k]) => k !== name))
  }
</script>

<!-- HOW IT LOOKS: defaults every element inherits until it sets its own. -->
<SidebarSection id="style" title="Style">
  {#snippet summary()}
    <span class="truncate">{fontLabel}</span>
    {#if colors.length > 0}
      <span class="flex shrink-0 gap-0.5">
        {#each colors.slice(0, 6) as [name, value] (name)}
          <span
            class="h-2.5 w-2.5 rounded-[2px] ring-1 ring-inset ring-white/10"
            style="background: {value}"
          ></span>
        {/each}
      </span>
    {/if}
  {/snippet}

  <SidebarRow label="Font">
    <Select
      value={font}
      options={fontOptions}
      onchange={(v) => app.updateScene({ font: v })}
    />
  </SidebarRow>

  <SidebarRow label="Opacity">
    <OpacityControl
      value={app.config.scene.opacity ?? 1}
      oninput={(e) => app.updateScene({ opacity: Number(e.target.value) })}
    />
  </SidebarRow>

  <div class="space-y-1.5">
    <div class="flex items-center justify-between">
      <span class="text-[11px] text-zinc-500">Colors</span>
      <button
        type="button"
        onclick={addColor}
        title="Add color"
        aria-label="Add color"
        class="h-5 w-5 rounded flex items-center justify-center text-zinc-500 cursor-pointer
               hover:text-zinc-200 hover:bg-[var(--panel3)] transition-colors"
      >
        <Plus size={12} />
      </button>
    </div>
    {#each colors as [name, value] (name)}
      <div class="flex items-center gap-1.5">
        <input
          type="color"
          {value}
          oninput={(e) => setColor(name, e.target.value)}
          class="h-7 w-7 shrink-0 rounded-[4px] border border-white/10 bg-transparent cursor-pointer p-0.5"
          title={value}
          aria-label="{name} color"
        />
        <input
          type="text"
          value={name}
          onchange={(e) => renameColor(name, e)}
          class="min-w-0 flex-1 h-7 rounded-[6px] border-0 bg-[var(--panel2)] px-2 text-xs
                 text-zinc-300 font-mono focus:outline-none focus:ring-1 focus:ring-ring"
          title="Color name — reference as ${name} in any color field"
          aria-label="{name} name"
        />
        <button
          type="button"
          onclick={() => removeColor(name)}
          title="Remove color"
          aria-label="Remove {name}"
          class="h-5 w-5 shrink-0 rounded flex items-center justify-center text-zinc-600 cursor-pointer
                 hover:text-zinc-300 hover:bg-[var(--panel3)] transition-colors"
        >
          <X size={11} />
        </button>
      </div>
    {:else}
      <p class="text-[10px] text-zinc-600">
        Name a color here to reuse it on any element.
      </p>
    {/each}
  </div>
</SidebarSection>
