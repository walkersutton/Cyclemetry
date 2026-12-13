import CreateClient from "./CreateClient";
import { CREATE_PAGE, SHARE_IMAGE } from "../../lib/site.mjs";

const { route, title, description } = CREATE_PAGE;

export const metadata = {
  title,
  description,
  alternates: { canonical: route },
  // Replaces the layout's openGraph rather than merging, so it restates the image.
  openGraph: {
    type: "website",
    url: route,
    siteName: "Cyclemetry",
    locale: "en_US",
    title,
    description,
    images: [SHARE_IMAGE],
  },
  twitter: { card: "summary_large_image", title, description, images: [SHARE_IMAGE.url] },
};

// The phone layout runs edge to edge and pads itself off the notch and home bar;
// the keyboard shrinks it instead of covering the dock.
export const viewport = {
  viewportFit: "cover",
  interactiveWidget: "resizes-content",
};

export default function CreatePage() {
  return <CreateClient />;
}
