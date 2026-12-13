import Image from "next/image";
import videos from "../content/videos/videos.json";
import { MAX_CLIP_SECONDS as BROWSER_MAX_SECONDS } from "../app/create/lib/background.js";
import DownloadButton from "./DownloadButton.jsx";
import HomeFooter from "./HomeFooter.jsx";
import HomeHero from "./HomeHero.jsx";
import { VideoGrid } from "./Videos.jsx";

const FEATURED_VIDEO_COUNT = 3;

const desktopFacts = [
  ["Any length", `Render the whole ride, not just ${BROWSER_MAX_SECONDS} seconds`],
  ["Up to 4K", "As a finished video or a transparent overlay"],
  ["Every number", "Speed, power, heart rate, cadence, gradient"],
  ["Your layout", "Move, resize, and restyle any element"],
];

// Crimson buttons go to the browser version and white ones to the desktop app.
export function Home() {
  return (
    <div className="home">
      <HomeHero />

      <section className="home-desktop" id="desktop">
        <Image
          src="/templates/crit/preview.jpg"
          width={1920}
          height={1080}
          sizes="(max-width: 1152px) 100vw, 1152px"
          alt="Race footage with speed, power, cadence, heart rate, a course map, and an elevation profile"
        />
        <div className="home-desktop-body">
          <div>
            <h2>Filming the whole ride?</h2>
            <p>
              The desktop app lays your data over the full video and keeps it in
              sync from the first minute to the last.
            </p>
            <DownloadButton />
          </div>
          <dl>
            {desktopFacts.map(([term, detail]) => (
              <div key={term}>
                <dt>{term}</dt>
                <dd>{detail}</dd>
              </div>
            ))}
          </dl>
        </div>
      </section>

      <section className="home-section" id="community">
        <div className="home-section-head">
          <h2 className="home-section-title">Rides from the community</h2>
          <a className="home-section-link" href="/videos/">
            All {videos.length} videos
            <svg
              width="17"
              height="17"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              strokeWidth="2"
              strokeLinecap="round"
              strokeLinejoin="round"
              aria-hidden="true"
            >
              <path d="M5 12h14m-7-7 7 7-7 7" />
            </svg>
          </a>
        </div>
        <VideoGrid limit={FEATURED_VIDEO_COUNT} />
        <p className="home-submit">
          Made something with Cyclemetry?{" "}
          <a href="/videos/submit/">Submit your video</a>
        </p>
      </section>

      <HomeFooter />
    </div>
  );
}
