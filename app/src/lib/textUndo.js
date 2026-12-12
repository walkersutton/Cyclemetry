/**
 * Undo/redo inside text fields.
 *
 * On macOS, WKWebView only undoes typing when a native Undo menu item asks it
 * to. Ours is custom (it undoes canvas edits), so ⌘Z in a text field did
 * nothing. These helpers let one Undo command serve whichever has focus.
 */

// Inputs with no text of their own; ⌘Z there shouldn't rewind typing elsewhere.
const NON_TEXT_INPUTS = new Set([
  'button',
  'checkbox',
  'color',
  'file',
  'image',
  'radio',
  'range',
  'reset',
  'submit',
])

/** @param {Element|null|undefined} el */
export function isTextField(el) {
  if (!el) return false
  if (el.tagName === 'INPUT') return !NON_TEXT_INPUTS.has(el.type)
  return el.tagName === 'TEXTAREA' || !!el.isContentEditable
}

/**
 * Undo or redo typing if a text field has focus.
 * @param {'undo'|'redo'} command
 * @returns {boolean} whether a text field had focus, i.e. the command is spent
 */
export function runTextCommand(command) {
  if (!isTextField(document.activeElement)) return false
  document.execCommand(command)
  return true
}
