import type { ComponentProps } from "react";
import type { Feature } from "@contract";
import Bridge from "./bridge/Bridge";

/** The slice's screen is the bridge. Its passport alone holds nothing of the ship, so there is nothing to draw then. */
export default function View(props: Feature | ComponentProps<typeof Bridge>) {
  return "agentReply" in props ? <Bridge {...props} /> : null;
}
