<script>
  import {
    Activity,
    Bike,
    Dumbbell,
    Flower2,
    Footprints,
    Mountain,
    Sailboat,
    Snowflake,
    Waves,
  } from 'lucide-svelte'
  import { sportKind } from '@/lib/sportKind.js'

  /** @type {{ sport?: string|null, size?: number }} */
  let { sport = null, size = 20 } = $props()

  const icons = {
    ride: Bike,
    walk: Footprints,
    climb: Mountain,
    water: Waves,
    paddle: Sailboat,
    snow: Snowflake,
    gym: Dumbbell,
    yoga: Flower2,
    other: Activity,
  }

  const kind = $derived(sportKind(sport))
  const Icon = $derived(icons[kind])
</script>

{#if kind === 'run'}
  <!-- Lucide has no running shoe; drawn on its 24px grid and 2px stroke. -->
  <svg
    xmlns="http://www.w3.org/2000/svg"
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    stroke-width="2"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    <path
      d="M2 7v10a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-.5c0-2-1.2-3.2-3-3.7l-3-.8L11 5.5C9.5 8.5 5.5 9 2 7Z"
    />
    <path d="M2 15h19.5" />
    <path d="m11 11 2-2" />
  </svg>
{:else}
  <Icon {size} aria-hidden="true" />
{/if}
