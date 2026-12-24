import { useState } from "react";
import { Clock3, Inbox as InboxIcon } from "lucide-react";
import { ToolRow } from "#controls";
import { useCopy, type Copy } from "#locale";
import type { Directory, Member } from "@contract";
import { useQueue, type InboxController } from "../../slices/shared/inbox/ui/web";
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
  directory,
  paused,
  inbox,
}: {
  member: Member;
  directory: Directory;
  paused: boolean;
  inbox?: InboxController;
}) {
  const t = useCopy(copy);
  const [schedulesOpen, setSchedulesOpen] = useState(false);
  const [inboxOpen, setInboxOpen] = useState(false);
  const queue = useQueue(inbox, member.id);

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
        badge={queue?.pendingCount ? String(queue.pendingCount) : undefined}
        open={inboxOpen}
        onToggle={() => setInboxOpen((v) => !v)}
      >
        <Inbox directory={directory} recipientId={member.id} inbox={inbox} paused={paused} />
      </ToolRow>
    </div>
  );
}
