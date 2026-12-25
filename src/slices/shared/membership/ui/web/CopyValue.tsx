import { useRef, useState } from "react";
import { CopyButton, Notice } from "#controls";
import { useCopy } from "#locale";
import { copy } from "./copy";
import styles from "./membership.module.css";

export function CopyValue({ value }: { value: string }) {
  const t = useCopy(copy);
  const field = useRef<HTMLElement>(null);
  const [copied, mark] = useState<"manual" | "copied">();
  return (
    <div className={styles.copyValue}>
      <div>
        <code aria-label={t.link} tabIndex={0} ref={field}>
          {value}
        </code>
        <CopyButton value={value} aria-label={t.copyLink} title={t.copyLink}
          onResult={(ok) => {
            const selection = window.getSelection();
            if (!ok && selection && field.current) selection.selectAllChildren(field.current);
            mark(ok ? "copied" : "manual");
          }} />
      </div>
      <Notice>{copied && t[copied]}</Notice>
    </div>
  );
}
