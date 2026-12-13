import { SITE_URL } from '../lib/site.mjs'

// /robots.txt: everything is open to every crawler, AI search crawlers
// included, except the API routes (stats and donations), which aren't pages.
export default function robots() {
  return {
    rules: [{ userAgent: '*', allow: '/', disallow: '/api/' }],
    sitemap: `${SITE_URL}/sitemap.xml`,
  }
}
