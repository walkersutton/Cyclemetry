<script>
  import { getContext } from 'svelte'
  import { Bug } from 'lucide-svelte'
  import * as backend from '@/api/backend.js'

  const app = getContext('app')

  // Only a failed render offers a report, and only while its own message shows.
  let failure = $derived(
    app.renderFailure && app.renderFailure.message === app.errorMessage
      ? app.renderFailure
      : null,
  )
  let reporting = $state(false)

  async function reportProblem() {
    if (!failure || reporting) return
    reporting = true
    try {
      await backend.reportRenderFailure(failure.message, failure.context)
    } catch (e) {
      app.errorMessage = `Could not open the GitHub issue: ${e?.message ?? e}`
    } finally {
      reporting = false
    }
  }
</script>

{#if app.successMessage}
  <div
    class="fixed bottom-4 left-1/2 -translate-x-1/2 z-[200] flex items-center gap-3 rounded-lg border border-emerald-500/30 bg-zinc-900 px-4 py-3 shadow-xl max-w-sm w-full"
    role="status"
  >
    <svg
      class="h-4 w-4 text-emerald-500 shrink-0"
      fill="none"
      viewBox="0 0 24 24"
      stroke="currentColor"
    >
      <path
        stroke-linecap="round"
        stroke-linejoin="round"
        stroke-width="2"
        d="M5 13l4 4L19 7"
      />
    </svg>
    <p class="text-sm text-zinc-200 flex-1 select-text cursor-text">
      {app.successMessage}
    </p>
  </div>
{:else if app.errorMessage}
  <div
    class="fixed bottom-4 left-1/2 -translate-x-1/2 z-[200] flex items-start gap-3 rounded-lg border border-destructive/30 bg-zinc-900 px-4 py-3 shadow-xl max-w-sm w-full"
    role="alert"
  >
    <svg
      class="h-4 w-4 text-destructive shrink-0 mt-0.5"
      fill="none"
      viewBox="0 0 24 24"
      stroke="currentColor"
    >
      <path
        stroke-linecap="round"
        stroke-linejoin="round"
        stroke-width="2"
        d="M12 9v2m0 4h.01m-6.938 4h13.856c1.54 0 2.502-1.667 1.732-3L13.732 4c-.77-1.333-2.694-1.333-3.464 0L3.34 16c-.77 1.333.192 3 1.732 3z"
      />
    </svg>
    <div class="flex-1 min-w-0 space-y-2">
      <p class="text-sm text-zinc-200 select-text cursor-text break-words">
        {app.errorMessage}
      </p>
      {#if failure}
        <button
          type="button"
          onclick={reportProblem}
          disabled={reporting}
          title="Opens a GitHub issue in your browser with the app version, system, graphics card, encoder and recent log lines filled in. Nothing is sent until you submit it there."
          class="inline-flex items-center gap-1.5 h-7 rounded-[6px] px-2.5 text-xs font-medium bg-[var(--panel2)] text-muted-foreground hover:bg-[var(--panel3)] hover:text-foreground transition-colors disabled:opacity-50 {reporting
            ? 'cursor-not-allowed'
            : 'cursor-pointer'}"
        >
          <Bug size={13} />
          {reporting ? 'Gathering details…' : 'Report a problem'}
        </button>
        <p class="text-[11px] text-zinc-500 leading-snug">
          Opens GitHub with your system details filled in. Nothing is sent
          until you submit it.
        </p>
      {/if}
    </div>
    <button
      onclick={() => app.clearError()}
      class="cursor-pointer text-zinc-500 hover:text-zinc-200 text-lg leading-none"
      aria-label="Dismiss">×</button
    >
  </div>
{/if}
