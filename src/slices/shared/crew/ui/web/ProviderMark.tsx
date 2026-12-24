// Adapted from Hornhoof V2. Copyright (c) 2026 Ivan Korol. See Hornhoof-LICENSE.txt.
import type { CSSProperties } from "react";
import { providerMark } from "./marks";
import { providerId } from "./catalog";
import styles from "./connect.module.css";

export function ProviderMark({ provider }: { provider: string }) {
  const id = providerId(provider);
  if (!id) return null;
  const image = providerMark(provider);
  return (
    <span aria-hidden="true" className={styles.mark} data-mark={id}>
      {image && (id === "codex" || id === "claude") ? (
        <span className={styles.symbol} style={{ "--mark": `url("${image}")` } as CSSProperties} />
      ) : image ? <img src={image} alt="" /> : (
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.8} strokeLinecap="round" strokeLinejoin="round">
          {id === "local_model" ? (
            <path d="M2.5 4H20l1.5 1.5V16h-19zM12 16v4.5M7 20.5h10" />
          ) : (
            <><circle cx="7" cy="12" r="4" /><path d="M11 12h10M18 12v4M21 12v3" /></>
          )}
        </svg>
      )}
    </span>
  );
}
