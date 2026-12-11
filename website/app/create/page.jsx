import CreateClient from "./CreateClient";

export const metadata = {
  title: "Make a ride overlay in your browser",
  description:
    "Drop in a GPX, FIT, or TCX file and an optional photo or clip, then export a cycling telemetry overlay as an mp4 or PNG. It runs on your device, nothing is uploaded, and there is nothing to install.",
  alternates: { canonical: "/create/" },
};

export default function CreatePage() {
  return <CreateClient />;
}
