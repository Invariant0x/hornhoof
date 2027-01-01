import type { ComponentPropsWithoutRef } from "react";
import styles from "./tabs.module.css";

/** A row of views of one screen, the open one underlined. The buttons are the caller's own, each with
 * `aria-pressed`; `className` is the row's place in a layout. */
export function Tabs({ className, ...props }: ComponentPropsWithoutRef<"nav">) {
  return <nav className={className ? `${styles.tabs} ${className}` : styles.tabs} {...props} />;
}
