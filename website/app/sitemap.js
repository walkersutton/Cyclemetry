import { CREATE_PAGE, absoluteUrl, listPages } from '../lib/site.mjs'

// /sitemap.xml: every MDX page (hidden ones too; they're public) plus /create.
export default function sitemap() {
  const pages = listPages({ includeHidden: true })
  const entries = pages.map((p) => ({
    url: absoluteUrl(p.route),
    ...((p.updated || p.date) && { lastModified: p.updated || p.date }),
    priority: p.route === '/' ? 1 : p.route === '/install/' || p.route === '/faq/' ? 0.8 : 0.5,
  }))
  const at = entries.findIndex((e) => e.url === absoluteUrl('/install/'))
  entries.splice(at < 0 ? entries.length : at + 1, 0, { url: absoluteUrl(CREATE_PAGE.route), priority: 0.8 })
  return entries
}
