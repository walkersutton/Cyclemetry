import { generateStaticParamsFor, importPage } from 'nextra/pages'
import { useMDXComponents as getMDXComponents } from '../../mdx-components'
import { SHARE_IMAGE, isBlogPost, jsonLdString, structuredDataFor } from '../../lib/site.mjs'

export const generateStaticParams = generateStaticParamsFor('mdxPath')

/** "/faq/" for ["faq"], "/" for the home page (trailingSlash is on). */
function routeFor(mdxPath) {
  return mdxPath?.length ? `/${mdxPath.join('/')}/` : '/'
}

export async function generateMetadata(props) {
  const params = await props.params
  const { metadata } = await importPage(params.mdxPath)
  const route = routeFor(params.mdxPath)
  const { title, description } = metadata
  // openGraph and twitter replace the layout's rather than merging with it,
  // so each page restates the share image.
  return {
    ...metadata,
    alternates: { canonical: route },
    openGraph: {
      type: isBlogPost(route) ? 'article' : 'website',
      url: route,
      siteName: 'Cyclemetry',
      locale: 'en_US',
      title,
      description,
      images: [SHARE_IMAGE],
    },
    twitter: { card: 'summary_large_image', title, description, images: [SHARE_IMAGE.url] },
  }
}

const Wrapper = getMDXComponents().wrapper

/** JSON-LD for the home page, FAQ, and blog posts. Never breaks the page. */
function structuredData(route) {
  try {
    return structuredDataFor(route)
  } catch {
    return []
  }
}

export default async function Page(props) {
  const params = await props.params
  const { default: MDXContent, toc, metadata, sourceCode } = await importPage(params.mdxPath)
  const jsonLd = structuredData(routeFor(params.mdxPath))
  return (
    <>
      {jsonLd.map((data) => (
        <script
          key={data['@type']}
          type="application/ld+json"
          dangerouslySetInnerHTML={{ __html: jsonLdString(data) }}
        />
      ))}
      <Wrapper toc={toc} metadata={metadata} sourceCode={sourceCode}>
        <MDXContent {...props} params={params} />
      </Wrapper>
    </>
  )
}
