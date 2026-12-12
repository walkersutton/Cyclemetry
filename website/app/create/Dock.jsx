'use client'

/**
 * Phone-only bottom dock: one button per tool. Pickers open in a drawer; Export
 * opens above the dock, and pressing it again closes it. Hidden on wider
 * screens, where every panel is on the page already.
 */

const ICONS = {
  ride: <path d="M3 12h4l3-8 4 16 3-8h4" />,
  background: (
    <>
      <rect x="3" y="3" width="18" height="18" rx="3" />
      <circle cx="9" cy="9" r="1.75" />
      <path d="m21 15-4.5-4.5L6 21" />
    </>
  ),
  template: (
    <>
      <rect x="3" y="3" width="18" height="18" rx="3" />
      <path d="M3 9h18M9 21V9" />
    </>
  ),
  export: <path d="M12 15V3m-4 4 4-4 4 4M5 13v6a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-6" />,
}

export default function Dock({ items, active, onSelect }) {
  return (
    <nav className="dock" aria-label="Editor tools">
      {items.map(({ id, label, done, primary, disabled }) => (
        <button
          key={id}
          type="button"
          className={`dock-item${active === id ? ' dock-on' : ''}${primary ? ' dock-primary' : ''}`}
          aria-expanded={active === id}
          disabled={disabled}
          onClick={() => onSelect(id)}
        >
          <span className="dock-icon">
            <svg
              width="22"
              height="22"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.75"
              strokeLinecap="round"
              strokeLinejoin="round"
              aria-hidden="true"
            >
              {ICONS[id]}
            </svg>
            {done && <span className="dock-dot" aria-hidden="true" />}
          </span>
          <span>{label}</span>
          {done && <span className="sr">, added</span>}
        </button>
      ))}
    </nav>
  )
}
