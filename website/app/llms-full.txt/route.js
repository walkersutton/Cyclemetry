import { buildLlmsFullTxt } from '../../lib/site.mjs'

// /llms-full.txt: the text of every page in one Markdown file, built from
// content/ at build time.
export const dynamic = 'force-static'

export function GET() {
  return new Response(buildLlmsFullTxt(), {
    headers: { 'Content-Type': 'text/plain; charset=utf-8' },
  })
}
