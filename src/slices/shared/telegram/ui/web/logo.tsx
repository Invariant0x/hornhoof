import type { SVGProps } from "react";

/** The mark of the service, drawn by hand: a paper plane in a circle. Decorative, so the button that holds it carries the name. */
export function Logo(props: SVGProps<SVGSVGElement>) {
  return (
    <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" {...props}>
      <circle cx="12" cy="12" r="10" />
      <path d="M6.5 11.5 17 7.5l-2 9.5-3.5-3M17 7.5l-7 6v3.5l1.5-2" />
    </svg>
  );
}
