import type { SVGProps } from "react";

/** The mark of the service, drawn by hand: Slack's four rounded rays turning around a hash, each a bar with a
    round nub beside its end, in the text colour. Decorative, so the button that holds it carries the name. */
export function Logo(props: SVGProps<SVGSVGElement>) {
  return (
    <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" strokeWidth="4.4" strokeLinecap="round" aria-hidden="true" {...props}>
      <path d="M8.83 15.17v6.31M2.52 15.17h0M8.83 8.83H2.52M8.83 2.52h0M15.17 8.83V2.52M21.48 8.83h0M15.17 15.17h6.31M15.17 21.48h0" />
    </svg>
  );
}
