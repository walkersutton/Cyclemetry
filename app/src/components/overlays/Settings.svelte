<script>
  import { getContext, onMount } from 'svelte'
  import WindowDragStrip from './WindowDragStrip.svelte'
  import { Film, Plug, SlidersHorizontal, X } from 'lucide-svelte'
  import { formatHomePath } from '../../lib/utils.js'
  import Select from '../ui/Select.svelte'
  import RiderWeightField from '../ui/RiderWeightField.svelte'
  import RiderZonesField from '../ui/RiderZonesField.svelte'
  import IntervalsConnectForm from '../ui/IntervalsConnectForm.svelte'
  import * as backend from '@/api/backend.js'

  const app = getContext('app')

  /** @type {{ onclose: () => void, section?: 'general'|'export'|'integrations' }} */
  let { onclose, section = 'general' } = $props()

  const sections = [
    { id: 'general', label: 'General', icon: SlidersHorizontal },
    { id: 'export', label: 'Export', icon: Film },
    { id: 'integrations', label: 'Integrations', icon: Plug },
  ]
  // Only the starting section comes from the caller; after that it's ours.
  // svelte-ignore state_referenced_locally
  let active = $state(section)
  let tabEls = $state({})

  // Standard vertical tab list: one tab stop, arrows move between sections.
  function onTabKeydown(e) {
    const i = sections.findIndex((s) => s.id === active)
    const last = sections.length - 1
    const next = {
      ArrowDown: i === last ? 0 : i + 1,
      ArrowUp: i === 0 ? last : i - 1,
      Home: 0,
      End: last,
    }[e.key]
    if (next === undefined) return
    e.preventDefault()
    active = sections[next].id
    tabEls[active]?.focus()
  }

  let effectiveOutputDir = $derived(app.effectiveOutputDir)
  let outputDirLabel = $derived(formatHomePath(effectiveOutputDir))

  function onKeydown(e) {
    if (e.key !== 'Escape') return
    // Back out of the key form first, then the whole dialog.
    if (active === 'integrations' && keyFormOpen) keyFormOpen = false
    else onclose()
  }

  const actionBtn =
    'shrink-0 cursor-pointer rounded-[6px] bg-[var(--panel3)] px-3 py-1.5 text-[13px] font-medium text-zinc-200 transition-[color,background-color,scale] duration-150 ease-out enabled:hover:bg-zinc-700 enabled:hover:text-zinc-100 enabled:active:scale-[0.97] disabled:cursor-not-allowed disabled:opacity-50'

  // null until the stored key has been looked up, so the row doesn't flash
  // "Connect" at someone who is already connected.
  let intervals = $state(null)
  let keyFormOpen = $state(false)
  let disconnecting = $state(false)

  async function loadIntervalsStatus() {
    try {
      intervals = await backend.intervalsStatus()
    } catch {
      intervals = { connected: false, athlete: null }
    }
    app.intervalsConnected = intervals.connected
  }

  async function handleIntervalsDisconnect() {
    disconnecting = true
    try {
      await backend.intervalsDisconnect()
      intervals = { connected: false, athlete: null }
      app.intervalsConnected = false
    } catch (err) {
      app.errorMessage = `Could not disconnect Intervals.icu: ${err?.message ?? err}`
    } finally {
      disconnecting = false
    }
  }

  onMount(() => {
    window.addEventListener('keydown', onKeydown)
    loadIntervalsStatus()
    return () => window.removeEventListener('keydown', onKeydown)
  })
</script>

<!-- Backdrop -->
<div
  role="dialog"
  aria-modal="true"
  aria-label="Settings"
  tabindex="-1"
  class="fixed inset-0 z-50 flex items-center justify-center pt-14"
>
  <div
    role="presentation"
    class="absolute inset-0 bg-black/60 backdrop-blur-sm"
    onmousedown={onclose}
  ></div>
  <WindowDragStrip />

  {#snippet row(title, description, control)}
    <div class="flex items-start justify-between gap-6 py-4">
      <div class="min-w-0">
        <p class="text-sm font-medium text-zinc-100">{title}</p>
        <p class="mt-0.5 text-[13px] text-zinc-400">{description}</p>
      </div>
      <div class="shrink-0">{@render control()}</div>
    </div>
  {/snippet}

  {#snippet unitsControl()}
    <div class="w-44">
      <Select
        value={app.units}
        options={[
          { value: 'metric', label: 'Metric (km, m, °C)' },
          { value: 'imperial', label: 'Imperial (mi, ft, °F)' },
        ]}
        onchange={(v) => (app.units = v)}
      />
    </div>
  {/snippet}

  {#snippet speedControl()}
    <div class="w-44">
      <Select
        value={app.compactUnits ? 'compact' : 'slash'}
        options={[
          { value: 'slash', label: 'km/h' },
          { value: 'compact', label: 'kmh' },
        ]}
        onchange={(v) => (app.compactUnits = v === 'compact')}
      />
    </div>
  {/snippet}

  {#snippet weightControl()}
    <!-- Matches the field's own width so its right edge lines up. -->
    <div class="w-[166px]"><RiderWeightField /></div>
  {/snippet}

  <!-- Panel: fixed size, so switching sections never moves the dialog. -->
  <div
    class="relative z-10 flex h-[420px] max-h-[80vh] w-[660px] flex-col rounded-xl border border-zinc-700 bg-[var(--panel)] shadow-2xl"
  >
    <!-- Header -->
    <div
      class="flex items-center justify-between px-5 py-4 border-b border-zinc-800 shrink-0"
    >
      <h2 class="text-[15px] font-semibold text-zinc-100">Settings</h2>
      <button
        onclick={onclose}
        class="cursor-pointer text-zinc-500 hover:text-zinc-200 transition-colors rounded-md p-0.5"
        aria-label="Close"
      >
        <X size={16} />
      </button>
    </div>

    <div class="flex min-h-0 flex-1">
      <!-- Sections -->
      <div
        role="tablist"
        aria-label="Settings sections"
        aria-orientation="vertical"
        tabindex="-1"
        onkeydown={onTabKeydown}
        class="w-[168px] shrink-0 space-y-1 border-r border-zinc-800 p-3"
      >
        {#each sections as s (s.id)}
          {@const Icon = s.icon}
          <button
            bind:this={tabEls[s.id]}
            role="tab"
            id="settings-tab-{s.id}"
            aria-selected={active === s.id}
            aria-controls="settings-panel-{s.id}"
            tabindex={active === s.id ? 0 : -1}
            onclick={() => (active = s.id)}
            class="flex h-8 w-full cursor-pointer items-center gap-2.5 rounded-[6px] px-2.5 text-left text-sm outline-none focus-visible:ring-1 focus-visible:ring-zinc-400
                   {active === s.id
              ? 'bg-zinc-800 font-medium text-zinc-100'
              : 'text-zinc-400 hover:bg-zinc-800/50 hover:text-zinc-100'}"
          >
            <Icon size={15} aria-hidden="true" />
            {s.label}
          </button>
        {/each}
      </div>

      <!-- All sections stay mounted: the weight field saves on blur, so
           unmounting it mid-edit could drop what was typed. -->
      <div class="min-w-0 flex-1 overflow-y-auto px-5">
        <div
          role="tabpanel"
          id="settings-panel-general"
          aria-labelledby="settings-tab-general"
          hidden={active !== 'general'}
        >
          <div class="divide-y divide-zinc-800">
            <!-- Applies to every readout left on Auto; per-element unit
                 overrides in the template still win. -->
            {@render row(
              'Units',
              'Used by readouts set to Auto.',
              unitsControl,
            )}
            {@render row(
              'Speed format',
              'How speed units are written.',
              speedControl,
            )}
            <!-- Powers the W/kg metric. Never written into the template, so
                 sharing a template can't leak it. -->
            {@render row(
              'Rider weight',
              'Used for W/kg. Stays on this device and is never saved to templates.',
              weightControl,
            )}
            <!-- Powers "color by zone" on meters, gauges and plots. Like
                 weight, never written into the template. -->
            <div class="py-4">
              <p class="text-sm font-medium text-zinc-100">Training zones</p>
              <p class="mt-0.5 mb-3 text-[13px] text-zinc-400">
                Used to color power and heart rate by zone. Stays on this device
                and is never saved to templates.
              </p>
              <RiderZonesField
                intervalsConnected={intervals?.connected === true}
              />
            </div>
          </div>
        </div>

        <div
          role="tabpanel"
          id="settings-panel-export"
          aria-labelledby="settings-tab-export"
          hidden={active !== 'export'}
        >
          <div class="py-4">
            <p class="text-sm font-medium text-zinc-100">Export folder</p>
            <p class="mt-0.5 text-[13px] text-zinc-400">
              Where exported overlays are saved.
            </p>
            <div
              class="mt-3 flex items-center gap-3 rounded-lg bg-[var(--panel2)] px-3 py-2"
            >
              <span
                class="min-w-0 flex-1 truncate font-mono text-[13px] text-zinc-200"
                title={effectiveOutputDir}
              >
                {outputDirLabel}
              </span>
              {#if app.outputDir}
                <button
                  onclick={() => app.resetOutputDir()}
                  class="shrink-0 cursor-pointer text-[13px] text-zinc-400 transition-colors hover:text-zinc-100"
                  >Reset</button
                >
              {/if}
              <button
                onclick={() =>
                  app.pickOutputDir().catch((e) => {
                    app.errorMessage = e?.message ?? String(e)
                  })}
                class={actionBtn}>Browse…</button
              >
            </div>
          </div>
        </div>

        <div
          role="tabpanel"
          id="settings-panel-integrations"
          aria-labelledby="settings-tab-integrations"
          hidden={active !== 'integrations'}
        >
          <div class="py-4">
            <p class="text-sm font-medium text-zinc-100">Activity sources</p>
            <p class="mt-0.5 text-[13px] text-zinc-400">
              Connected services appear when you load an activity.
            </p>
            <div class="mt-3">
              {#if keyFormOpen}
                <IntervalsConnectForm
                  onconnected={(status) => {
                    intervals = status
                    keyFormOpen = false
                  }}
                  oncancel={() => (keyFormOpen = false)}
                />
              {:else}
                <div
                  class="flex items-center gap-3 rounded-lg bg-[var(--panel2)] px-3 py-2.5"
                >
                  <div class="min-w-0 flex-1">
                    <p class="text-sm text-zinc-100">Intervals.icu</p>
                    <p class="truncate text-[13px] text-zinc-400">
                      {#if !intervals}
                        Checking…
                      {:else if intervals.connected}
                        Connected{intervals.athlete
                          ? ` as ${intervals.athlete}`
                          : ''}
                      {:else}
                        Not connected
                      {/if}
                    </p>
                  </div>
                  {#if intervals?.connected}
                    <button
                      onclick={handleIntervalsDisconnect}
                      disabled={disconnecting}
                      title="Forget the API key stored on this computer"
                      class={actionBtn}>Disconnect</button
                    >
                  {:else if intervals}
                    <button
                      onclick={() => (keyFormOpen = true)}
                      class={actionBtn}>Connect…</button
                    >
                  {/if}
                </div>
              {/if}
            </div>
          </div>
        </div>
      </div>
    </div>
  </div>
</div>
