import CreateClient from "./CreateClient";

export const metadata = {
  title: "Make a ride overlay in your browser",
  description:
    "Drop in a GPX, FIT, or TCX file and an optional photo or clip, then export a cycling telemetry overlay as an mp4 or PNG. It runs on your device, nothing is uploaded, and there is nothing to install.",
  alternates: { canonical: "/create/" },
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
