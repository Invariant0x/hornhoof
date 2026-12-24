import { Check, CheckCheck, Clock3 } from "lucide-react";
import type { Receipt } from "@contract";
import { useCopy } from "#locale";
import { workChatCopy } from "./workChatCopy";
import s from "./workChat.module.css";

/** One mark for delivered, two for read; the words are for a screen reader and the tooltip. */
export function ReceiptMark({ receipt }: { receipt: Receipt }) {
  const t = useCopy(workChatCopy);
  const Icon = receipt === "deferred" ? Clock3 : receipt === "read" ? CheckCheck : Check;
  return (
    <span className={s.receipt} data-receipt={receipt} title={t[receipt]}>
      <Icon aria-hidden />
      <span className={s.sr}>{t[receipt]}</span>
    </span>
  );
}
