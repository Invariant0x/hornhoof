// Adapted from Hornhoof V2. Copyright (c) 2026 Ivan Korol. See Hornhoof-LICENSE.txt.
import type { ReactNode } from "react";
import { providerId, type ProviderId } from "./catalog";
import styles from "./connect.module.css";

const MARKS: Record<ProviderId, ReactNode> = {
  claude: (
    <path d="M8 1.6v3.6M8 10.8v3.6M1.6 8h3.6M10.8 8h3.6M3.5 3.5l2.5 2.5M10 10l2.5 2.5M12.5 3.5 10 6M6 10l-2.5 2.5" />
  ),
  codex: (
    <>
      <rect x="1.5" y="2.5" width="13" height="11" rx="2.5" />
      <path d="M4.6 6.2 6.9 8l-2.3 1.8M8.6 10.2h2.8" />
    </>
  ),
  kimi: <path className={styles.fill} d="M10.2 1.9a6.3 6.3 0 1 0 3.9 9.4 5 5 0 0 1-3.9-9.4z" />,
  glm: (
    <>
      <circle cx="8" cy="8" r="6.5" />
      <path d="M5.4 5.4h5.2l-5.2 5.2h5.2" />
    </>
  ),
  antigravity: <path d="M2.5 14V8.5a5.5 5.5 0 0 1 11 0V14M6 14V9.5a2 2 0 0 1 4 0V14" />,

  custom_api: (
    <>
      <circle cx="5" cy="8" r="2.8" />
      <path d="M7.8 8h6.4M12 8v2.4M14.2 8v1.6" />
    </>
  ),
  local_model: (
    <>
      <path d="M2.5 4H20l1.5 1.5V16h-19z" />
      <path d="M12 16V20.5M7 20.5H17" />
    </>
  ),
};

// AccountTable uses KeyIcon and the non-Egypt MachineIcon for custom connections.
// The radio or the account's text already supplies the accessible name.
export function ProviderMark({ provider }: { provider: string }) {
  const id = providerId(provider);
  if (!id) return null;
  return (
    <span aria-hidden="true" className={styles.mark} data-mark={id}>
      <svg
        viewBox={id === "local_model" ? "0 0 24 24" : "0 0 16 16"}
        fill="none"
        stroke="currentColor"
        strokeWidth={id === "local_model" ? 1.9 : 1.6}
        strokeLinecap="round"
        strokeLinejoin="round"
      >
        {MARKS[id]}
      </svg>
    </span>
  );
}
