"use client";

import { useEffect, useState } from "react";
import { detectPlatform } from "./InstallDownloadGrid";

const PLATFORMS = { macos: "Mac", windows: "Windows", linux: "Linux" };

/** There's no phone app, so a phone gets the general button, not a guess. */
function detectDesktop() {
  return /iphone|ipad|android/i.test(navigator.userAgent)
    ? null
    : detectPlatform();
}

/** The desktop download, named for the visitor's computer, with the rest beside it. */
export default function DownloadButton() {
  const [platform, setPlatform] = useState(null);
  useEffect(() => setPlatform(detectDesktop()), []);
  const others = Object.entries(PLATFORMS).filter(([id]) => id !== platform);

  return (
    <div className="home-download">
      <a
        className="home-button home-button-light"
        href={platform ? `/install/${platform}/` : "/install/"}
      >
        <svg
          width="18"
          height="18"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="2.2"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <path d="M12 4v11m-5-5 5 5 5-5M5 20h14" />
        </svg>
        {platform
          ? `Download for ${PLATFORMS[platform]}`
          : "Get the desktop app"}
      </a>
      <span className="home-download-others">
        {platform ? "Also for " : "For "}
        {others.map(([id, name], i) => (
          <span key={id}>
            {i > 0 && (i === others.length - 1 ? " and " : ", ")}
            <a href={`/install/${id}/`}>{name}</a>
          </span>
        ))}
      </span>
    </div>
  );
}
