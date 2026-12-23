import { Check, CheckCheck, Clock3 } from "lucide-react";
import type { Receipt } from "@contract";
import { tr } from "./labels";
import styles from "./Bridge.module.css";

/** One mark for delivered, two for read; the words are for a screen reader and the tooltip. */
export function ReceiptMark({ receipt }: { receipt?: Receipt }) {
  if (!receipt) return null;
  const words = receipt === "deferred" ? tr("Ждёт") : receipt === "read" ? tr("Прочитано") : tr("Доставлено");
  const Icon = receipt === "deferred" ? Clock3 : receipt === "read" ? CheckCheck : Check;
  return (
    <span className={styles.receipt} data-receipt={receipt} role="img" aria-label={words} title={words}>
      <Icon aria-hidden />
    </span>
  );
}
