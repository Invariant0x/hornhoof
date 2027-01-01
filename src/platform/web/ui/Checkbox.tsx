import type { InputHTMLAttributes, ReactNode } from "react";
import styles from "./checkbox.module.css";

type Props = Omit<InputHTMLAttributes<HTMLInputElement>, "type" | "className" | "children"> & { className?: string; children: ReactNode };

/** A tick and its words, the whole line clickable. The browser's own input takes the keys, the form and the
 * label; the box drawn beside it is what is seen. `className` is the label's: its place in a layout. */
export function Checkbox({ className, title, children, ...props }: Props) {
  return (
    <label title={title} className={className ? `${styles.check} ${className}` : styles.check}>
      <i className={styles.mark}>
        <input type="checkbox" {...props} />
        <b aria-hidden />
      </i>
      {children}
    </label>
  );
}
