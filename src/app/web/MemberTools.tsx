import { useState, type ReactNode } from "react";
import { Blocks, ChevronDown, ChevronRight, Clock3, Inbox as InboxIcon, RadioTower, Search, ShieldAlert, Telescope } from "lucide-react";
import { Badge, Button, CutFrame } from "#controls";
import { useCopy, type Copy } from "#locale";
import type { Directory, Member } from "@contract";
import { skillIds } from "../../slices/crew/ui/web";
import { inboxBadgeText, useQueue, type InboxController } from "../../slices/inbox/ui/web";
import Inbox from "../../slices/inbox/ui/web";
import Operations, { watchesOps } from "../../slices/operations/ui/web";
import Schedules from "../../slices/schedules/ui/web";
import Skills from "../../slices/skills/ui/web";
import Research from "../../slices/research/ui/web/view";
import {
  Signals,
  Pathfinding,
} from "./world";
import styles from "./memberTools.module.css";

type ToolsCopy = {
  region: string;
  skills: string;
  research: string;
  signals: string;
  pathfinding: string;
  schedules: string;
  operations: string;
  inbox: string;
  open: string;
  busy: string;
  blocked: string;
  queued: (n: number) => string;
  unread: (n: number) => string;
};

const copy: Copy<ToolsCopy> = {
  en: {
    region: "Agent controls",
    skills: "Skill blocks",
    research: "Research",
    signals: "Comms",
    pathfinding: "Scouting",
    schedules: "Schedules",
    operations: "Operations watch",
    inbox: "Inbox",
    open: "Open",
    busy: "Busy",
    blocked: "Blocked",
    queued: (n) => `${n} queued`,
    unread: (n) => `${n} unread`,
  },
  ru: {
    region: "Управление агентом",
    skills: "Блоки навыков",
    research: "Обзоры",
    signals: "Связь",
    pathfinding: "Разведка",
    schedules: "Расписание",
    operations: "Операционный контроль",
    inbox: "Входящие",
    open: "Свободно",
    busy: "В работе",
    blocked: "Блок",
    queued: (n) => `В очереди: ${n}`,
    unread: (n) => `Новых: ${n}`,
  },
  "pt-BR": {
    region: "Controles do agente",
    skills: "Blocos de habilidades",
    research: "Pesquisa",
    signals: "Comunicações",
    pathfinding: "Reconhecimento",
    schedules: "Agendamentos",
    operations: "Controle operacional",
    inbox: "Caixa de entrada",
    open: "Livre",
    busy: "Ocupado",
    blocked: "Bloqueado",
    queued: (n) => `${n} na fila`,
    unread: (n) => `${n} não lidas`,
  },
};

function Expandable({
  title,
  icon,
  badge,
  open,
  onToggle,
  children,
}: {
  title: string;
  icon: ReactNode;
  badge?: string;
  open: boolean;
  onToggle: () => void;
  children: ReactNode;
}) {
  return (
    <CutFrame as="section" className={styles.section}>
      <Button
        type="button"
        variant="ghost"
        className={styles.toggle}
        aria-expanded={open}
        onClick={onToggle}
      >
        <span className={styles.heading}>
          {icon}
          <span>{title}</span>
        </span>
        <span className={styles.meta}>
          {badge && <Badge>{badge}</Badge>}
          {open ? <ChevronDown size={15} aria-hidden /> : <ChevronRight size={15} aria-hidden />}
        </span>
      </Button>
      {open && <div className={styles.body}>{children}</div>}
    </CutFrame>
  );
}

export function MemberTools({
  member,
  directory,
  paused,
  inbox,
  onSkillsMutate,
}: {
  member: Member;
  directory: Directory;
  paused: boolean;
  inbox?: InboxController;
  onSkillsMutate?: () => void;
}) {
  const t = useCopy(copy);
  const hasOpsWatch = watchesOps(skillIds(member));
  const [skillsOpen, setSkillsOpen] = useState(false);
  const [researchOpen, setResearchOpen] = useState(false);
  const [signalsOpen, setSignalsOpen] = useState(false);
  const [pathfindingOpen, setPathfindingOpen] = useState(false);
  const [schedulesOpen, setSchedulesOpen] = useState(false);
  const [opsOpen, setOpsOpen] = useState(false);
  const [inboxOpen, setInboxOpen] = useState(false);
  const queue = useQueue(inbox, member.id);

  return (
    <div className={styles.tools} role="region" aria-label={t.region}>
      <Expandable
        title={t.skills}
        icon={<Blocks aria-hidden />}
        open={skillsOpen}
        onToggle={() => setSkillsOpen((v) => !v)}
      >
        <Skills directory={directory} initialAgentId={member.id} paused={paused} owner onMutate={onSkillsMutate} />
      </Expandable>

      <Expandable
        title={t.research}
        icon={<Search aria-hidden />}
        open={researchOpen}
        onToggle={() => setResearchOpen((v) => !v)}
      >
        <Research directory={directory} initialAnalystId={member.id} paused={paused} owner />
      </Expandable>

      <Expandable
        title={t.signals}
        icon={<RadioTower aria-hidden />}
        open={signalsOpen}
        onToggle={() => setSignalsOpen((v) => !v)}
      >
        <Signals directory={directory} initialOfficerId={member.id} paused={paused} owner />
      </Expandable>

      <Expandable
        title={t.pathfinding}
        icon={<Telescope aria-hidden />}
        open={pathfindingOpen}
        onToggle={() => setPathfindingOpen((v) => !v)}
      >
        <Pathfinding directory={directory} initialScoutId={member.id} paused={paused} owner />
      </Expandable>

      <Expandable
        title={t.schedules}
        icon={<Clock3 aria-hidden />}
        open={schedulesOpen}
        onToggle={() => setSchedulesOpen((v) => !v)}
      >
        <Schedules memberId={member.id} paused={paused} />
      </Expandable>

      {hasOpsWatch && (
        <Expandable
          title={t.operations}
          icon={<ShieldAlert aria-hidden />}
          open={opsOpen}
          onToggle={() => setOpsOpen((v) => !v)}
        >
          <Operations memberId={member.id} directory={directory} paused={paused} />
        </Expandable>
      )}

      <Expandable
        title={t.inbox}
        icon={<InboxIcon aria-hidden />}
        badge={inboxBadgeText(queue, t)}
        open={inboxOpen}
        onToggle={() => setInboxOpen((v) => !v)}
      >
        <Inbox directory={directory} recipientId={member.id} inbox={inbox} />
      </Expandable>
    </div>
  );
}
