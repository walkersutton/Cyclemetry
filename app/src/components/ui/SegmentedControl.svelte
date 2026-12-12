<script>
  import { cn } from '@/lib/utils.js'

  // Pick one of a few short options that are all worth seeing at once.
  // Native radios underneath, so arrow keys and screen readers just work.
  let {
    value,
    // [{ value, label }]
    options = [],
    ariaLabel,
    onchange,
    class: className = '',
  } = $props()

  const name = $props.id()
</script>

<div
  role="radiogroup"
  aria-label={ariaLabel}
  class={cn('flex h-7 rounded-[6px] bg-[var(--panel2)] p-0.5', className)}
>
  {#each options as opt (opt.value)}
    <label
      class={cn(
        'flex flex-1 items-center justify-center whitespace-nowrap rounded-[4px] px-1.5 text-[11px] cursor-pointer',
        'transition-colors duration-[80ms] has-focus-visible:ring-1 has-focus-visible:ring-ring',
        value === opt.value
          ? 'bg-zinc-700 text-zinc-100'
          : 'text-zinc-500 hover:text-zinc-300',
      )}
    >
      <input
        type="radio"
        {name}
        value={opt.value}
        checked={value === opt.value}
        onchange={() => onchange?.(opt.value)}
        class="sr-only"
      />
      {opt.label}
    </label>
  {/each}
</div>
