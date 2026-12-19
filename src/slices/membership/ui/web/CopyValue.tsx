import { useRef, useState } from "react";
import { Check, Copy } from "lucide-react";
import { Button, Notice } from "#controls";
import { useCopy } from "#locale";
import { copy } from "./copy";
import styles from "./membership.module.css";

export function CopyValue({ value, command = false }: { value: string; command?: boolean }) {
  const t = useCopy(copy);
  const field = useRef<HTMLElement>(null);
  const [copied, mark] = useState<"manual" | "copied">();
  const label = command ? t.copyCommand : t.copyLink;
  async function write() {
    try {
      await navigator.clipboard.writeText(value);
      mark("copied");
    } catch {
      const selection = window.getSelection();
      if (selection && field.current) selection.selectAllChildren(field.current);
      mark("manual");
    }
  }
  return (
    <div className={styles.copyValue}>
      <div>
        <code aria-label={command ? t.commandLabel : t.link} tabIndex={0} ref={field}>
          {value}
        </code>
        <Button onClick={write} aria-label={label} title={label}>
          {copied === "copied" ? <Check aria-hidden /> : <Copy aria-hidden />}
        </Button>
      </div>
      <Notice>{copied && t[copied]}</Notice>
    </div>
  );
}
