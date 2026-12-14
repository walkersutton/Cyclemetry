// Site facts and page index shared by the sitemap, robots.txt, llms.txt,
// llms-full.txt, canonical URLs, and structured data. Everything here reads
// content/ at build time, so those outputs follow the docs instead of going
// stale beside them.

import fs from 'node:fs'
import path from 'node:path'

export const SITE_URL = 'https://cyclemetry.walkersutton.com'
export const SITE_NAME = 'Cyclemetry'
export const REPO_URL = 'https://github.com/walkersutton/cyclemetry'
export const AUTHOR = { '@type': 'Person', name: 'Walker Sutton', url: 'https://github.com/walkersutton' }

export const SITE_DESCRIPTION =
  'Free, open-source app for cycling telemetry video overlays. Turn a GPX, FIT, or TCX ride file into speed, power, heart rate, elevation, cadence, and route map overlays synced to your footage.'

/** Social share image, served from public/og.jpg (made by scripts/make-share-image.py). */
export const SHARE_IMAGE = {
  url: '/og.jpg',
  width: 1200,
  height: 630,
  alt: 'Cyclemetry: cycling telemetry video overlays',
}

/** /create is an app route, not an MDX page, so its copy lives here. */
export const CREATE_PAGE = {
  route: '/create/',
  title: 'Make a ride overlay in your browser',
  description:
    'Drop in a GPX, FIT, or TCX file and an optional photo or clip, then export a cycling telemetry overlay as an mp4 or PNG. It runs on your device, nothing is uploaded, and there is nothing to install.',
}

/** Short facts for llms.txt. Keep in step with the FAQ when the app changes. */
export const KEY_FACTS = [
  'Price: free and open source under the MIT license. No account, subscription, or upload; it runs on your own computer.',
  'Platforms: macOS (Apple Silicon and Intel), Windows, and Linux desktop apps, plus a browser version at https://cyclemetry.walkersutton.com/create/.',
  'Ride data in: GPX, FIT, and TCX files from any bike computer or app (Garmin, Wahoo, Hammerhead, Strava, and others), a direct import from Intervals.icu, or the GPS track recorded inside a GoPro video (desktop app).',
  'Metrics: speed, power, W/kg, heart rate, cadence, elevation, gradient, temperature, gears, distance, time, a live route map, elevation and metric plots, and any custom numeric field the device recorded.',
  'Video out (desktop): a transparent overlay as ProRes 4444 or QuickTime Animation .mov for your editor, or a finished H.264 .mp4 with the overlay burned onto your footage. Templates are authored at 4K.',
  'Video out (browser): portrait clips up to 60 seconds as .mp4, or a PNG still, made on your device.',
  'Sync: lines up with your footage using the recording time stored in the video file, with a drag-to-nudge offset.',
  'Templates: built-in templates you can restyle in a drag-and-drop editor, or build your own and share them.',
]

// Read only while the site builds (every page using this is prerendered), so
// keep the bundler from tracing the whole project from process.cwd().
const CONTENT_DIR = path.join(/*turbopackIgnore: true*/ process.cwd(), 'content')

/** Evaluate a Nextra _meta.js (a plain object literal) without bundler help. */
function readMeta(dir) {
  const file = path.join(/*turbopackIgnore: true*/ dir, '_meta.js')
  if (!fs.existsSync(/*turbopackIgnore: true*/ file)) return {}
  const src = fs.readFileSync(/*turbopackIgnore: true*/ file, 'utf8').replace(/^\s*export\s+default\s+/m, 'return ')
  try {
    return new Function(src)() ?? {}
  } catch {
    return {}
  }
}

function isHidden(entry) {
  return entry && typeof entry === 'object' && entry.display === 'hidden'
}

/** Split YAML-ish frontmatter (flat key: value lines) from an MDX source. */
export function parseFrontMatter(src) {
  const match = src.match(/^---\r?\n([\s\S]*?)\r?\n---\r?\n?/)
  if (!match) return { data: {}, body: src }
  const data = {}
  for (const line of match[1].split(/\r?\n/)) {
    const kv = line.match(/^([\w-]+):\s*(.*)$/)
    if (!kv) continue
    let value = kv[2].trim()
    if (/^(["']).*\1$/.test(value)) value = value.slice(1, -1).replace(/\\"/g, '"')
    data[kv[1]] = value
  }
  return { data, body: src.slice(match[0].length) }
}

/**
 * Every MDX page, in sidebar order, as
 * { route, file, title, description, date, updated, hidden, body }.
 * Routes always end in a slash to match next.config's trailingSlash.
 */
export function listPages({ includeHidden = false, dir = CONTENT_DIR, base = '/', hiddenParent = false } = {}) {
  const meta = readMeta(dir)
  const entries = fs.readdirSync(/*turbopackIgnore: true*/ dir, { withFileTypes: true })
  const names = new Map()
  for (const e of entries) {
    if (e.isDirectory()) names.set(e.name, e)
    else if (e.name.endsWith('.mdx')) names.set(e.name.slice(0, -4), e)
  }
  const order = [...Object.keys(meta).filter((k) => names.has(k)), ...[...names.keys()].filter((k) => !(k in meta)).sort()]
  // index first, whatever _meta says.
  order.sort((a, b) => (a === 'index' ? -1 : b === 'index' ? 1 : 0))

  const pages = []
  for (const name of order) {
    const entry = names.get(name)
    const hidden = hiddenParent || isHidden(meta[name])
    if (hidden && !includeHidden) continue
    if (entry.isDirectory()) {
      pages.push(...listPages({ includeHidden, dir: path.join(/*turbopackIgnore: true*/ dir, name), base: `${base}${name}/`, hiddenParent: hidden }))
      continue
    }
    const file = path.join(/*turbopackIgnore: true*/ dir, entry.name)
    const { data, body } = parseFrontMatter(fs.readFileSync(/*turbopackIgnore: true*/ file, 'utf8'))
    pages.push({
      route: name === 'index' ? base : `${base}${name}/`,
      file,
      title: data.title ?? name,
      description: data.description ?? '',
      date: data.date,
      updated: data.updated,
      hidden,
      body,
    })
  }
  return pages
}

export function findPage(route) {
  return listPages({ includeHidden: true }).find((p) => p.route === route)
}

/** The newest version in the changelog, e.g. "0.4.2". */
export function latestVersion() {
  const meta = readMeta(path.join(/*turbopackIgnore: true*/ CONTENT_DIR, 'changelog'))
  const key = Object.keys(meta).find((k) => k !== 'index')
  if (!key) return undefined
  const label = typeof meta[key] === 'string' ? meta[key] : meta[key]?.title ?? key
  return String(label).replace(/^v/, '').replace(/-/g, '.')
}

export const absoluteUrl = (route) => `${SITE_URL}${route}`

// ─── MDX → plain Markdown ───────────────────────────────────────────────────

/** Drop JSX tags outside inline code; keep the text between them. */
function stripTags(line) {
  return line
    .split('`')
    .map((part, i) => (i % 2 ? part : part.replace(/<\/?[A-Za-z][\w.]*(\s[^<>]*)?\/?>/g, '')))
    .join('`')
}

/**
 * MDX body as Markdown that reads on its own: no imports, components, or JSX
 * comments, and site links made absolute.
 */
export function mdxToMarkdown(body) {
  const out = []
  let fence = false
  let svg = false // inline icons are markup only
  for (const raw of body.split(/\r?\n/)) {
    if (/^\s*(```|~~~)/.test(raw)) {
      fence = !fence
      out.push(raw)
      continue
    }
    if (fence) {
      out.push(raw)
      continue
    }
    if (/^\s*(import|export)\s/.test(raw)) continue
    if (svg || /<svg[\s>]/.test(raw)) {
      svg = !/<\/svg>/.test(raw)
      continue
    }
    let line = raw.replace(/\{\/\*.*?\*\/\}/g, '')
    if (/^\s*<[A-Za-z][^>]*\/>\s*$/.test(line)) continue // a lone component like <Home />
    const stripped = stripTags(line)
    if (stripped !== line) {
      // A line that was only markup goes; text inside markup loses its indent.
      if (!stripped.trim()) continue
      line = stripped.trim()
    }
    out.push(line.replace(/\]\(\//g, `](${SITE_URL}/`))
  }
  return out
    .join('\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim()
}

/** Markdown inline syntax to plain text (links keep their text). */
export function markdownToText(md) {
  return md
    .replace(/!\[[^\]]*\]\([^)]*\)/g, '')
    .replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
    .replace(/\*\*([^*]+)\*\*/g, '$1')
    .replace(/(^|\W)\*([^*\n]+)\*(?=\W|$)/g, '$1$2')
    .replace(/`([^`]+)`/g, '$1')
    .replace(/^\s*[-*]\s+/gm, '• ')
    .replace(/[ \t]+\n/g, '\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim()
}

// ─── llms.txt ───────────────────────────────────────────────────────────────

function section(route) {
  if (route.startsWith('/blog/')) return 'Blog'
  if (route.startsWith('/changelog/') || route === '/contributing/') return 'Optional'
  return 'Docs'
}

function linkLine(p) {
  const url = absoluteUrl(p.route)
  return p.description ? `- [${p.title}](${url}): ${p.description}` : `- [${p.title}](${url})`
}

function header() {
  const version = latestVersion()
  return [
    `# ${SITE_NAME}`,
    '',
    `> ${SITE_DESCRIPTION}`,
    '',
    ...KEY_FACTS.map((f) => `- ${f}`),
    ...(version ? [`- Latest version: ${version}. Release notes: ${SITE_URL}/changelog/`] : []),
    `- Source code: ${REPO_URL}`,
  ]
}

/** llms.txt: what Cyclemetry is, then every page with a one-line summary. */
export function buildLlmsTxt() {
  const pages = listPages().filter((p) => p.route !== '/')
  const groups = { Docs: [], Blog: [], Optional: [] }
  for (const p of pages) groups[section(p.route)].push(p)
  // /create is an app route; it belongs with the docs, right after Install.
  const create = { ...CREATE_PAGE, title: 'Try in browser: ' + CREATE_PAGE.title }
  const afterInstall = groups.Docs.findIndex((p) => !p.route.startsWith('/install/'))
  groups.Docs.splice(afterInstall < 0 ? groups.Docs.length : afterInstall, 0, create)

  const lines = header()
  for (const [name, list] of Object.entries(groups)) {
    if (!list.length) continue
    lines.push('', `## ${name}`, '', ...list.map(linkLine))
  }
  lines.push('', `The full text of every page is at ${SITE_URL}/llms-full.txt.`)
  return lines.join('\n') + '\n'
}

/** llms-full.txt: the same header, then the text of every page. */
export function buildLlmsFullTxt() {
  const lines = header()
  const pages = listPages()
  for (const p of pages) {
    const text = mdxToMarkdown(p.body)
    // Pages that are a single component (home, templates, videos) have no
    // prose of their own; their title and description still say what's there.
    const hasHeading = /^#\s/m.test(text)
    lines.push('', '---', '', `URL: ${absoluteUrl(p.route)}`, '')
    if (!hasHeading) lines.push(`# ${p.title}`, '')
    if (p.description && !text.includes(p.description)) lines.push(p.description, '')
    if (text) lines.push(text)
    if (p.route === '/install/') {
      lines.push('', '---', '', `URL: ${absoluteUrl(CREATE_PAGE.route)}`, '', `# ${CREATE_PAGE.title}`, '', CREATE_PAGE.description)
    }
  }
  return lines.join('\n').replace(/\n{3,}/g, '\n\n') + '\n'
}

// ─── Structured data (JSON-LD) ──────────────────────────────────────────────

function softwareApplication() {
  const version = latestVersion()
  return {
    '@context': 'https://schema.org',
    '@type': 'SoftwareApplication',
    name: SITE_NAME,
    description: SITE_DESCRIPTION,
    url: `${SITE_URL}/`,
    downloadUrl: `${SITE_URL}/install/`,
    image: absoluteUrl(SHARE_IMAGE.url),
    applicationCategory: 'MultimediaApplication',
    applicationSubCategory: 'Video overlay editor',
    operatingSystem: 'macOS, Windows, Linux',
    ...(version && { softwareVersion: version, releaseNotes: `${SITE_URL}/changelog/` }),
    isAccessibleForFree: true,
    offers: { '@type': 'Offer', price: '0', priceCurrency: 'USD' },
    license: 'https://opensource.org/licenses/MIT',
    author: AUTHOR,
    sameAs: [REPO_URL],
  }
}

function webSite() {
  return {
    '@context': 'https://schema.org',
    '@type': 'WebSite',
    name: SITE_NAME,
    url: `${SITE_URL}/`,
    description: SITE_DESCRIPTION,
  }
}

/** FAQ questions are the ### headings; the answer runs to the next heading or rule. */
export function faqItems(body) {
  const md = mdxToMarkdown(body)
  const items = []
  let current = null
  let fence = false
  for (const line of md.split('\n')) {
    if (/^\s*(```|~~~)/.test(line)) fence = !fence
    const q = !fence && line.match(/^###\s+(.+)$/)
    if (q) {
      current = { question: q[1].trim(), answer: [] }
      items.push(current)
    } else if (!fence && (/^#{1,2}\s/.test(line) || /^---\s*$/.test(line))) {
      current = null
    } else if (current) {
      current.answer.push(line)
    }
  }
  return items
    .map((i) => ({ question: i.question, answer: markdownToText(i.answer.join('\n')) }))
    .filter((i) => i.answer)
}

function faqPage(page) {
  return {
    '@context': 'https://schema.org',
    '@type': 'FAQPage',
    url: absoluteUrl(page.route),
    mainEntity: faqItems(page.body).map((i) => ({
      '@type': 'Question',
      name: i.question,
      acceptedAnswer: { '@type': 'Answer', text: i.answer },
    })),
  }
}

function blogPosting(page) {
  return {
    '@context': 'https://schema.org',
    '@type': 'BlogPosting',
    headline: page.title,
    description: page.description,
    url: absoluteUrl(page.route),
    mainEntityOfPage: absoluteUrl(page.route),
    image: absoluteUrl(SHARE_IMAGE.url),
    ...(page.date && { datePublished: page.date }),
    ...((page.updated || page.date) && { dateModified: page.updated || page.date }),
    author: AUTHOR,
    publisher: { '@type': 'Organization', name: SITE_NAME, url: `${SITE_URL}/`, logo: `${SITE_URL}/logo.png` },
  }
}

export const isBlogPost = (route) => route.startsWith('/blog/') && route !== '/blog/'

/** JSON-LD objects for a route; empty when the page has none. */
export function structuredDataFor(route) {
  if (route === '/') return [softwareApplication(), webSite()]
  if (route !== '/faq/' && !isBlogPost(route)) return []
  const page = findPage(route)
  if (!page) return []
  return route === '/faq/' ? [faqPage(page)] : [blogPosting(page)]
}

/** For a <script type="application/ld+json">: JSON with "<" escaped so it can't close the tag. */
export const jsonLdString = (data) => JSON.stringify(data).replace(/</g, '\\u003c')
