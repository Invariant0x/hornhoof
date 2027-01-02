import { useState } from "react";
import { Clock3, Inbox as InboxIcon } from "lucide-react";
import { ToolRow } from "#controls";
import { useCopy, type Copy } from "#locale";
import type { Member } from "@contract";
import { useQueue } from "../../slices/shared/inbox/ui/web";
import Inbox from "../../slices/shared/inbox/ui/web";
import Schedules, { timersOf, type useTimers } from "../../slices/shared/schedules/ui/web";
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
  timers,
  revision,
}: {
  member: Member;
  paused: boolean;
  /** There is a server to keep letters. */
  server: boolean;
  timers?: ReturnType<typeof useTimers>;
  revision?: string;
}) {
  const t = useCopy(copy);
  const [schedulesOpen, setSchedulesOpen] = useState(false);
  const [inboxOpen, setInboxOpen] = useState(false);
  const queue = useQueue(server ? member.id : undefined, revision);
  const { own, unread, count } = timersOf(timers?.data, member.id);

  return (
    <div className={styles.tools} role="region" aria-label={t.region}>
      <ToolRow
        title={t.schedules}
        icon={<Clock3 aria-hidden />}
        badge={count ? String(count) : undefined}
        open={schedulesOpen}
        onToggle={() => setSchedulesOpen((v) => !v)}
      >
        <Schedules memberId={member.id} paused={paused} own={own} unread={unread} onChanged={timers?.reread} />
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
