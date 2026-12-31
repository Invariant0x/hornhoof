import { useState } from "react";
import { Clock3, Inbox as InboxIcon } from "lucide-react";
import { ToolRow } from "#controls";
import { useCopy, type Copy } from "#locale";
import type { Member } from "@contract";
import { useQueue } from "../../slices/shared/inbox/ui/web";
import Inbox from "../../slices/shared/inbox/ui/web";
import Schedules from "../../slices/shared/schedules/ui/web";
import styles from "./memberTools.module.css";

type ToolsCopy = {
  region: string;
  schedules: string;
  inbox: string;
};

const copy: Copy<ToolsCopy> = {
  en: {
    region: "Agent controls",
    schedules: "Schedules",
    inbox: "Inbox",
  },
  ru: {
    region: "Управление агентом",
    schedules: "Расписание",
    inbox: "Входящие",
  },
  "pt-BR": {
    region: "Controles do agente",
    schedules: "Agendamentos",
    inbox: "Caixa de entrada",
  },
};

export function MemberTools({
  member,
  paused,
  server,
  revision,
}: {
  member: Member;
  paused: boolean;
  /** There is a server to keep letters. */
  server: boolean;
  revision?: string;
}) {
  const t = useCopy(copy);
  const [schedulesOpen, setSchedulesOpen] = useState(false);
  const [inboxOpen, setInboxOpen] = useState(false);
  const queue = useQueue(server ? member.id : undefined, revision);

  return (
    <div className={styles.tools} role="region" aria-label={t.region}>
      <ToolRow
        title={t.schedules}
        icon={<Clock3 aria-hidden />}
        open={schedulesOpen}
        onToggle={() => setSchedulesOpen((v) => !v)}
      >
        <Schedules memberId={member.id} paused={paused} />
      </ToolRow>

      <ToolRow
        title={t.inbox}
        icon={<InboxIcon aria-hidden />}
        badge={queue?.letters.length ? String(queue.letters.length) + (queue.more ? "+" : "") : undefined}
        open={inboxOpen}
        onToggle={() => setInboxOpen((v) => !v)}
      >
        <Inbox recipientId={server ? member.id : undefined} revision={revision} />
      </ToolRow>
    </div>
  );
}
