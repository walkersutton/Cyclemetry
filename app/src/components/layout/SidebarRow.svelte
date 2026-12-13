<script>
  // One setting: label on the left, control filling the rest. Every sidebar
  // section lines up on the same label column.
  let { label, title, children } = $props()
</script>

<div class="grid grid-cols-[64px_minmax(0,1fr)] items-center gap-2" {title}>
  <span class="text-[11px] text-zinc-500">{label}</span>
  {@render children?.()}
</div>
