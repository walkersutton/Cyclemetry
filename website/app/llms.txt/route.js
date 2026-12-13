import { buildLlmsTxt } from '../../lib/site.mjs'

// /llms.txt (llmstxt.org): a Markdown index of the site for AI tools, built
// from content/ when the site is built, so it can't drift from the pages.
export const dynamic = 'force-static'

export function GET() {
  return new Response(buildLlmsTxt(), {
    headers: { 'Content-Type': 'text/plain; charset=utf-8' },
  })
}
