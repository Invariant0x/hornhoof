import { useState } from "react";
import { RotateCcw } from "lucide-react";
import { api } from "#api";
import { Button, Window, Notice, dialogStyles } from "#controls";
import { useCopy } from "#locale";
import type { Member } from "@contract";
import s from "./profile.module.css";

const copy = {
  en: {
    title: "Reset memory",
    confirm: "Reset memory for {name}? The private chat will be erased.",
    cancel: "Cancel", failed: "Could not reset memory. Check your connection and try again.",
  },
  ru: {
    title: "Обнулить память",
    confirm: "Обнулить память агента {name}? Личная переписка сотрётся.",
    cancel: "Отмена", failed: "Не удалось обнулить память. Проверьте подключение и повторите.",
  },
  "pt-BR": {
    title: "Zerar memória",
    confirm: "Zerar a memória de {name}? A conversa privada será apagada.",
    cancel: "Cancelar", failed: "Não foi possível zerar a memória. Verifique a conexão e tente novamente.",
  },
};

export function MemoryReset({member, disabled}:{member:Member;disabled:boolean}) {
  const t = useCopy(copy);
  const [step, change] = useState<"closed"|"confirm"|"saving"|"error">("closed");
  const busy = step === "saving";
  if (member.kind !== "agent" || member.excluded) return null;
  async function confirm(){
    if (busy || disabled) return;
    change("saving");
    try {
      await api("/api/shared/crew/reset-memory", {method:"POST",body:JSON.stringify({
        memberId:member.id,expectedResetAt:member.memoryResetAt ?? 0,
      })});
      change("closed");
    } catch { change("error"); }
  }
  const close=()=>{ if(!busy)change("closed"); };
  return <>
    <Button className={s.resetMemory} variant="ghost" disabled={disabled || busy} onClick={()=>change("confirm")}>
      <RotateCcw /> {t.title}
    </Button>
    {step!=="closed" && <Window title={t.title} size="note" onClose={close}>
      <div className={dialogStyles.consent}>
        <p className={dialogStyles.consentMeta}>{t.confirm.replace("{name}",member.name)}</p>
        {step==="error" && <Notice error>{t.failed}</Notice>}
        <div className={dialogStyles.consentActions}>
          <Button variant="ghost" disabled={busy} onClick={close}>{t.cancel}</Button>
          <Button variant="danger" disabled={disabled || busy} onClick={()=>void confirm()}>{t.title}</Button>
        </div>
      </div>
    </Window>}
  </>;
}
