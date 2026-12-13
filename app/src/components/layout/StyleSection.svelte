<script>
  import { getContext } from 'svelte'
  import { Plus, X } from 'lucide-svelte'
  import { aspectLabel, sameAspect } from '@/lib/templateVariants.js'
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

  // ── Layouts per output shape (template variants) ────────────────────────
  let outputShape = $derived(aspectLabel(app.outputWidth, app.outputHeight))
  let activeShape = $derived(
    aspectLabel(app.config?.scene?.width, app.config?.scene?.height),
  )
  let layoutFitsOutput = $derived(
    sameAspect(
      app.config?.scene?.width,
      app.config?.scene?.height,
      app.outputWidth,
      app.outputHeight,
    ),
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

  <!-- Layouts: one per output shape. The one closest to the output is
       active and edited on the canvas; the others are kept for when
       the output changes shape. -->
  <div class="space-y-1.5">
    <span class="text-[11px] text-zinc-500">Layouts</span>
    <div class="flex flex-wrap gap-1.5">
      <span
        class="h-6 rounded-[6px] bg-[var(--panel2)] px-2 text-[10px] leading-6 text-foreground ring-1 ring-primary/60"
        title="The layout you're editing">{activeShape}</span
      >
      {#each app.config.variants ?? [] as v, i (i)}
        <span
          class="flex h-6 items-center gap-1 rounded-[6px] bg-[var(--panel2)] pl-2 pr-1 text-[10px] text-zinc-400"
          >{aspectLabel(v.width, v.height)}
          <button
            type="button"
            title="Remove this layout"
            aria-label="Remove the {aspectLabel(v.width, v.height)} layout"
            onclick={() => app.removeLayoutVariant(i)}
            class="cursor-pointer rounded-sm p-0.5 text-zinc-600 hover:text-foreground transition-colors duration-[150ms]"
            ><X size={10} /></button
          ></span
        >
      {/each}
    </div>
    {#if !layoutFitsOutput && outputShape}
      <button
        type="button"
        onclick={() => app.addLayoutForOutput()}
        class="h-7 w-full rounded-[6px] bg-[var(--panel2)] px-2 text-[11px] text-zinc-300
           hover:text-foreground cursor-pointer transition-colors duration-[150ms]"
        >Make a {outputShape} layout</button
      >
      <p class="text-[10px] text-zinc-600">
        The output is {outputShape} but this layout is {activeShape}. A separate
        layout lets you arrange the overlay for that shape.
      </p>
    {/if}
  </div>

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
