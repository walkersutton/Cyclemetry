"use client";

import { useState } from "react";
import Image from "next/image";
import templates from "../public/create/manifest.json";
import DownloadButton from "./DownloadButton.jsx";

const FIRST_TEMPLATE = "climb";

/** Pick a template here, then carry on in the browser editor with it chosen. */
export default function HomeHero() {
  const [template, setTemplate] = useState(
    () => templates.find((t) => t.id === FIRST_TEMPLATE) ?? templates[0],
  );

  return (
    <section className="home-hero">
      <div className="home-hero-intro">
        <h1 className="home-title">Put your ride on your footage.</h1>
        <p className="home-lede">
          Pick a look, add your ride file, and get a video with your route,
          distance, and climbing drawn on it.
        </p>
      </div>

      <div className="home-stage">
        <img
          src={template.preview}
          alt={`${template.name} template on cycling footage`}
        />
      </div>

      <div className="home-hero-controls">
        <div className="home-looks" role="group" aria-label="Template">
          {templates.map((t) => (
            <button
              key={t.id}
              type="button"
              aria-pressed={t === template}
              onClick={() => setTemplate(t)}
            >
              <Image src={t.preview} alt="" width={180} height={320} />
              <span>{t.name}</span>
            </button>
          ))}
        </div>

        <a
          className="home-button home-button-main"
          href={`/create/?template=${template.id}`}
        >
          Make your video in the browser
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
        <p className="home-button-note">
          Free, with nothing to download. Your first clip takes under a minute.
        </p>

        <div className="home-hero-desktop">
          <p>
            <strong>Filming the whole ride?</strong> Use the desktop app.
          </p>
          <DownloadButton />
        </div>
      </div>
    </section>
  );
}
