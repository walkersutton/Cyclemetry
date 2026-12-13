import { Layout, Navbar } from 'nextra-theme-docs'
import { Head } from 'nextra/components'
import { getPageMap } from 'nextra/page-map'
import Script from 'next/script'
import GitHubStarsLink from '../components/GitHubStarsLink'
import 'nextra-theme-docs/style.css'
import './globals.css'

export const metadata = {
  metadataBase: new URL('https://cyclemetry.walkersutton.com'),
  title: {
    template: '%s — Cyclemetry',
    default: 'Cyclemetry — Cycling Telemetry Video Overlays',
  },
  description:
    'Free, open-source app for cycling telemetry video overlays. Turn a GPX, FIT, or TCX ride file into speed, power, heart rate, elevation, cadence, and route map overlays synced to your footage.',
  keywords: [
    'cycling telemetry overlay',
    'GPX video overlay',
    'FIT file video overlay',
    'cycling video data overlay',
    'Garmin VIRB alternative',
    'GoPro telemetry extractor alternative',
    'bike data overlay software',
    'cycling YouTube overlay tool',
  ],
  openGraph: {
    type: 'website',
    locale: 'en_US',
    siteName: 'Cyclemetry',
  },
}

const navbar = (
  <Navbar
    logo={
      <span className="cyclemetry-navbar-logo">
        <img src="/logo.svg" alt="" width="24" height="24" className="cyclemetry-navbar-logo-mark" />
        Cyclemetry
      </span>
    }
  >
    <a className="cyclemetry-navbar-link" href="/install/">Install</a>
    <a className="cyclemetry-navbar-link" href="/blog/">Blog</a>
    <GitHubStarsLink />
  </Navbar>
)

export default async function RootLayout({ children }) {
  return (
    <html lang="en" dir="ltr" suppressHydrationWarning>
      {/* Dark-only site: without this, phones in light mode get a white status bar. */}
      <Head backgroundColor={{ dark: '#09090b', light: '#09090b' }}>
        <link rel="icon" type="image/svg+xml" href="/logo.svg" />
        <link rel="icon" type="image/png" sizes="512x512" href="/logo.png?v=3" />
        <link rel="icon" href="/favicon.ico?v=3" />
        <link rel="shortcut icon" href="/favicon.ico?v=3" />
      </Head>
      <body>
        {/* Pageviews go to stats.walkersutton.com by way of this domain
            (/api/s.js and /api/e) so ad blockers let them through. stats.js
            counts client-side navigations itself. */}
        <Script
          src="/api/s.js"
          data-site-id="cyclemetry.walkersutton.com"
          data-api="/api/e"
          strategy="afterInteractive"
        />
        <Layout
          navbar={navbar}
          pageMap={await getPageMap()}
          docsRepositoryBase="https://github.com/walkersutton/cyclemetry/blob/main/website"
          darkMode={false}
          nextThemes={{ defaultTheme: 'dark', forcedTheme: 'dark' }}
          sidebar={{ defaultMenuCollapseLevel: 1 }}
          editLink="Edit this page on GitHub"
        >
          {children}
        </Layout>
      </body>
    </html>
  )
}
