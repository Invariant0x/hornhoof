import type { ComponentPropsWithRef, ReactNode } from "react";
import { CutFrame } from "./controls";
import styles from "./card.module.css";

/** A titled card of a settings page. The header is as high with its action as without, so cards side by side keep their lines. */
export function Card({ icon, heading, headingId, action, className = "", children, ...props }: Omit<ComponentPropsWithRef<"section">, "title"> & {
  icon: ReactNode;
  heading: ReactNode;
  headingId?: string;
  action?: ReactNode;
}) {
  return (
    <CutFrame as="section" className={styles.card + " " + className} {...props}>
      <div className={styles.head}>
        <h2 id={headingId}>{icon}{heading}</h2>
        {action}
      </div>
      {children}
    </CutFrame>
  );
}

/** One field with its button beside it; a button with words goes under the field on a phone. */
export function FieldRow({ as: Tag = "div", className = "", ...props }: ComponentPropsWithRef<"form"> & { as?: "div" | "form" }) {
  return <Tag {...(props as object)} className={styles.row + " " + className} />;
}
