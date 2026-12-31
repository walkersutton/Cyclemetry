<script>
  import { getContext, onMount } from 'svelte'
  import { Eye, EyeOff } from 'lucide-svelte'
  import { open as openExternal } from '@tauri-apps/plugin-shell'
  import * as backend from '@/api/backend.js'

  // Paste-a-key form shared by the activity picker and Settings. The backend
  // checks the key against intervals.icu before storing it on this machine.
  /** @type {{ onconnected: (status: import('@/api/backend.js').IntervalsStatus) => void, oncancel: () => void }} */
  let { onconnected, oncancel } = $props()

  const app = getContext('app')

  let apiKey = $state('')
  // Only ever reveals what's being typed; a stored key never leaves the backend.
  let showKey = $state(false)
  let connecting = $state(false)
  let error = $state(null)
  // Also pull in the rider's training zones for "color by zone". On unless
  // they already have zones set, so connecting never overwrites their own.
  let syncZones = $state(!app.riderZones)
  let keyInput = $state(null)
  let root = $state(null)

  onMount(() => {
    // Scroll the whole card, not just the field: errors show on its last line.
    root?.scrollIntoView({ block: 'nearest' })
    keyInput?.focus({ preventScroll: true })
  })

  async function handleSubmit(e) {
    e.preventDefault()
    if (!apiKey.trim() || connecting) return
    connecting = true
    error = null
    try {
      const status = await backend.intervalsConnect(apiKey)
      app.intervalsConnected = status.connected
      if (syncZones) {
        // Best effort: an account with no zones set still connects fine,
        // and the zones can be pulled in later where they're used.
        await app.syncIntervalsZones().catch(() => {})
      }
      onconnected(status)
    } catch (err) {
      error = err?.message ?? String(err)
    } finally {
      connecting = false
    }
  }
</script>

<div bind:this={root} class="scroll-my-4 rounded-lg bg-[var(--panel2)] p-4">
  <div class="flex items-center justify-between">
    <h3 class="text-sm font-medium text-zinc-100">Connect Intervals.icu</h3>
    <button
      type="button"
      onclick={oncancel}
      class="cursor-pointer text-[13px] text-zinc-400 transition-colors hover:text-zinc-100"
    >
      Cancel
    </button>
  </div>
  <p class="mt-1.5 text-sm text-zinc-400">
    Paste your API key from
    <button
      type="button"
      onclick={() => openExternal('https://intervals.icu/settings')}
      class="cursor-pointer text-zinc-100 underline decoration-zinc-500 underline-offset-2 transition-colors hover:decoration-zinc-100"
      >Intervals.icu settings</button
    >, under Developer Settings.
  </p>
  <form class="mt-3 flex items-center gap-2" onsubmit={handleSubmit}>
    <div class="relative min-w-0 flex-1">
      <input
        bind:this={keyInput}
        type={showKey ? 'text' : 'password'}
        bind:value={apiKey}
        placeholder="API key"
        autocomplete="off"
        spellcheck="false"
        aria-label="Intervals.icu API key"
        aria-invalid={!!error}
        class="h-9 w-full rounded-[6px] border-0 bg-[var(--panel3)] pl-3 pr-10 text-sm text-zinc-100 outline-none placeholder:text-zinc-400 focus:ring-1 focus:ring-zinc-400"
      />
      <!-- mousedown is cancelled so the field keeps focus and its caret. -->
      <button
        type="button"
        onmousedown={(e) => e.preventDefault()}
        onclick={() => (showKey = !showKey)}
        aria-label={showKey ? 'Hide API key' : 'Show API key'}
        title={showKey ? 'Hide API key' : 'Show API key'}
        class="absolute inset-y-0 right-0 flex w-9 cursor-pointer items-center justify-center rounded-[6px] text-zinc-400 outline-none transition-colors hover:text-zinc-100 focus-visible:ring-1 focus-visible:ring-zinc-400"
      >
        {#if showKey}
          <EyeOff size={16} aria-hidden="true" />
        {:else}
          <Eye size={16} aria-hidden="true" />
        {/if}
      </button>
    </div>
    <button
      type="submit"
      disabled={!apiKey.trim() || connecting}
      class="inline-flex h-9 min-w-24 cursor-pointer items-center justify-center rounded-[6px] bg-primary px-4 text-sm font-medium text-primary-foreground transition-[background-color,scale] duration-150 ease-out enabled:hover:bg-[var(--accent-hover)] enabled:active:scale-[0.97] disabled:cursor-not-allowed disabled:opacity-50"
    >
      {connecting ? 'Checking…' : 'Connect'}
    </button>
  </form>
  <label class="mt-3 flex cursor-pointer items-center gap-2">
    <input type="checkbox" bind:checked={syncZones} class="accent-primary" />
    <span class="text-[13px] text-zinc-300"
      >Also use my power and heart-rate zones for zone colors</span
    >
  </label>
  {#if error}
    <p
      role="alert"
      class="mt-2 text-[13px] text-red-400 select-text cursor-text"
    >
      {error}
    </p>
  {:else}
    <p class="mt-2 text-[13px] text-zinc-400">
      Saved on this computer and only sent to intervals.icu.
    </p>
  {/if}
</div>
