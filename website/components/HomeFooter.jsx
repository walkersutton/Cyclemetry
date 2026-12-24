const GITHUB = "https://github.com/walkersutton/cyclemetry";

const groups = [
  [
    "Make a video",
    [
      ["In your browser", "/create/"],
      ["Templates", "/templates/"],
      ["Rider videos", "/videos/"],
    ],
  ],
  [
    "Desktop app",
    [
      ["Mac", "/install/macos/"],
      ["Windows", "/install/windows/"],
      ["Linux", "/install/linux/"],
      ["Changelog", "/changelog/"],
    ],
  ],
  [
    "Learn more",
    [
      ["FAQ", "/faq/"],
      ["Comparison", "/comparison/"],
      ["Blog", "/blog/"],
    ],
  ],
  [
    "Open source",
    [
      ["GitHub", GITHUB],
      ["Report a problem", `${GITHUB}/issues`],
      ["Contributing", "/contributing/"],
      ["Code signing policy", "/code-signing/"],
    ],
  ],
];

/** The home page has no sidebar, so this is its way to the rest of the site. */
export default function HomeFooter() {
  return (
    <footer className="home-footer">
      <div>
        <span className="cyclemetry-navbar-logo">
          <img src="/logo.svg" alt="" width="24" height="24" />
          Cyclemetry
        </span>
        <p>
          Free and open source, by{" "}
          <a href="https://github.com/walkersutton">Walker Sutton</a>.
        </p>
      </div>
      <nav aria-label="Footer">
        {groups.map(([title, links]) => (
          <div key={title}>
            <h2>{title}</h2>
            <ul>
              {links.map(([name, href]) => (
                <li key={href}>
                  <a href={href}>{name}</a>
                </li>
              ))}
            </ul>
          </div>
        ))}
      </nav>
    </footer>
  );
}
