/* Pack-agnostic side cards for Stage 8 world entity clicks and Department Mode.
   Covers every entity type (employee/house, subscription supply, machine hub, goal monument,
   department statue, orchestrator residence, and full Department Mode with overview + management).
   Contains zero theme-specific words; adapts automatically to the active theme's CSS surface tokens. */

import type {
  PlanShare,
  WorldLiveAgent,
  WorldLiveDepartment,
  WorldLiveGoal,
  WorldLiveMachine,
  WorldLiveSnapshot,
  WorldLiveSubscription,
} from '@hornhoof/protocol/world';
import { useEffect, useId, useState } from 'react';
import { api } from '../api';
import { deptLabel, errorText, Phrase, useLanguage, useT } from '../i18n';
import { PROVIDER_NAMES } from '../providers';
import type { AgentCardView, Department, Employee, Me, Org, ProviderId } from '../types';
import { ApprovalPolicy } from '../ui/ApprovalPolicy';
import { Bar, fullness, percent } from '../ui/Bar';
import { BriefingPanel } from '../ui/Briefing';
import { DeptBranchesIfKept } from '../ui/DeptBranches';
import { Edge } from '../ui/Edge';
import { PersonIcon, ProviderMark } from '../ui/icons';
import { cardModel, ModelLine } from '../ui/ModelLine';
import { Age } from '../ui/PlanLimits';
import { Repositories } from '../ui/RepoSettings';
import { ResetWords, useNow } from '../ui/reset';
import { StaffCard } from '../ui/StaffCard';
import { DeptSubUnits } from '../ui/SubUnits';
import { clock, untilReset } from '../ui/subscription';
import { OneShotMarks } from '../ui/TaskWorkflow';
import { employeeKind, WorkerMark } from '../ui/WorkerMark';
import type { CityBuilding } from '../world/city-layout';
import type { DepartmentFocusSpec, DepartmentWorkLinkKind } from '../world/department-focus';
import type { ResidentEntity } from '../world/residents';
import { say } from '@hornhoof/protocol';

export type WorldSelection =
  | { kind: 'agent'; agentId: string; resident?: ResidentEntity; building?: CityBuilding }
  | { kind: 'subscription'; subscriptionId: string; building: CityBuilding }
  | { kind: 'machine'; machineId: string; building: CityBuilding }
  | { kind: 'goal'; goalId: string; building: CityBuilding }
  | { kind: 'statue'; departmentId: string; building: CityBuilding }
  | { kind: 'orchestrator'; building?: CityBuilding }
  | { kind: 'department'; departmentId: string; building?: CityBuilding };

export type WorldSideCardsProps = Readonly<{
  me: Me;
  org: Org;
  snapshot: WorldLiveSnapshot;
  selection: WorldSelection | null;
  departmentFocus: DepartmentFocusSpec | null;
  residents: readonly ResidentEntity[];
  wakeStatus: string | null;
  canRelocateBuilding: (building: CityBuilding) => boolean;
  onClose: () => void;
  onSelectAgent: (agentId: string) => void;
  onSelectDepartment: (departmentId: string) => void;
  onWakeAgent: (agentId: string) => void;
  onStartRelocate: (building: CityBuilding) => void;
  onOpenAgent: (agentId: string) => void;
  onOpenOrchestrator: () => void;
  onOpenTask?: (taskId: string) => void;
  onOpenGoal?: (goalId: string) => void;
  onOpenTracker?: (departmentId: string) => void;
  onOpenTab?: (tab: 'subscriptions' | 'machines') => void;
  onHire?: (dept: Department) => void;
}>;

function formatRam(bytes: number | null): string {
  if (!bytes || !Number.isFinite(bytes)) return '-';
  const gb = Math.round((bytes / 1024 ** 3) * 10) / 10;
  return `${gb} GB`;
}

function CardHeader({
  title,
  subtitle,
  badge,
  badgeColor,
  onClose,
}: {
  title: string;
  subtitle?: string;
  badge?: string;
  badgeColor?: string;
  onClose: () => void;
}) {
  const t = useT();
  return (
    <header className="dv-drawer-h world-card-head">
      <div className="world-card-titles">
        <div className="world-card-title-row">
          {badgeColor && <span className="world-banner-dot" style={{ backgroundColor: badgeColor }} aria-hidden="true" />}
          <h3>{title}</h3>
          {badge && <span className="world-card-badge">{badge}</span>}
        </div>
        {subtitle && <p className="muted world-card-sub">{subtitle}</p>}
      </div>
      <button className="btn small ghost" type="button" onClick={onClose} aria-label={t.skins.worldCard.close}>
        {t.skins.worldCard.close}
      </button>
    </header>
  );
}

/* House or Resident -> Employee side card with level, task, subscription, machine, history, simple quick chat and full window link. */
function AgentSideCard({
  agent,
  resident,
  building,
  snapshot,
  wakeStatus,
  canRelocate,
  onClose,
  onSelectDepartment,
  onWakeAgent,
  onStartRelocate,
  onOpenAgent,
  onOpenTask,
}: {
  agent: WorldLiveAgent | null;
  resident?: ResidentEntity;
  building?: CityBuilding;
  snapshot: WorldLiveSnapshot;
  wakeStatus: string | null;
  canRelocate: boolean;
  onClose: () => void;
  onSelectDepartment: (departmentId: string) => void;
  onWakeAgent: (agentId: string) => void;
  onStartRelocate: (building: CityBuilding) => void;
  onOpenAgent: (agentId: string) => void;
  onOpenTask?: (taskId: string) => void;
}) {
  const t = useT();
  const wc = t.skins.worldCard;
  const [cardDetail, setCardDetail] = useState<AgentCardView | null>(null);
  const agentId = agent?.id ?? resident?.agentId ?? '';

  useEffect(() => {
    if (!agentId || resident?.roleClass === 'day_laborer') {
      setCardDetail(null);
      return;
    }
    let alive = true;
    void api
      .get<AgentCardView>(`/api/agents/${encodeURIComponent(agentId)}`)
      .then(data => {
        if (alive) setCardDetail(data);
      })
      .catch(() => {
        if (alive) setCardDetail(null);
      });
    return () => {
      alive = false;
    };
  }, [agentId, resident?.roleClass]);

  const name = agent?.name ?? resident?.name ?? building?.label ?? agentId;
  const roleClass = resident?.roleClass ?? agent?.roleClass ?? 'executor';
  const liveState = resident?.liveState ?? agent?.liveState ?? 'idle';
  const level = agent?.level ?? resident?.level ?? 1;
  const acceptedTasks = agent?.acceptedTasks ?? resident?.acceptedTasks ?? 0;
  const nextRemaining = agent?.nextLevelRemaining ?? resident?.nextLevelRemaining ?? 0;
  const deptId = agent?.departmentId ?? resident?.departmentId ?? building?.departmentId ?? null;
  const dept = deptId ? snapshot.departments.find(d => d.id === deptId) : null;
  const sub = agent?.subscriptionId ? snapshot.subscriptions.find(s => s.id === agent.subscriptionId) : null;
  const machine = agent?.machineId ? snapshot.machines.find(m => m.id === agent.machineId) : null;
  const currentTask = agent?.currentTask ?? resident?.currentTask ?? null;
  const history = cardDetail?.changes?.slice(0, 4) ?? [];
  const runsWith = cardDetail ? cardModel(cardDetail) : null;

  return (
    <aside className="dv-drawer world-card" data-testid="world-side-card" data-card-kind="agent" aria-label={name}>
      <CardHeader
        title={name}
        subtitle={wc.roleClasses[roleClass]}
        badge={wc.liveStates[liveState]}
        onClose={onClose}
      />
      <div className="dv-drawer-b world-card-body">
        <dl className="world-card-grid">
          <div>
            <dt>{wc.level}</dt>
            <dd data-testid="world-card-level">
              {roleClass === 'day_laborer' ? '-' : wc.levelShort(level)}
            </dd>
          </div>
          <div>
            <dt>{wc.acceptedTasks}</dt>
            <dd>{acceptedTasks}</dd>
          </div>
          <div>
            <dt>{wc.toNextLevel}</dt>
            <dd>{nextRemaining > 0 ? nextRemaining : wc.maxLevel}</dd>
          </div>
          <div>
            <dt>{wc.department}</dt>
            <dd>
              {dept ? (
                <button className="world-link-btn" type="button" onClick={() => onSelectDepartment(dept.id)}>
                  {dept.name}
                </button>
              ) : (
                wc.cityWide
              )}
            </dd>
          </div>
          <div>
            <dt>{wc.subscription}</dt>
            <dd>{sub ? `${sub.label} (${PROVIDER_NAMES[sub.provider]})` : agent?.model || wc.unassigned}</dd>
          </div>
          {runsWith && (
            <div>
              <dt>{t.agent.model}</dt>
              <dd data-testid="world-card-model"><ModelLine shown={runsWith} /></dd>
            </div>
          )}
          <div>
            <dt>{wc.machine}</dt>
            <dd>{machine ? machine.hostname : resident?.machineHostname ?? wc.unassigned}</dd>
          </div>
        </dl>

        <section className="world-card-section">
          <h4>{wc.currentTask}</h4>
          {currentTask ? (
            <button
              className="world-task-pill"
              type="button"
              onClick={() => onOpenTask?.(currentTask.id)}
            >
              <strong>#{currentTask.number}</strong> {currentTask.title}
            </button>
          ) : (
            <p className="muted">{wc.noCurrentTask}</p>
          )}
        </section>

        <section className="world-card-section">
          <h4>{wc.history}</h4>
          {history.length > 0 ? (
            <ul className="world-card-list">
              {history.map((ch, idx) => (
                <li key={`${ch.at}-${ch.field}-${idx}`}>
                  <span>{ch.field}</span>
                  <small className="muted">{ch.personName ?? ch.actingAgent?.name ?? (ch.byOrchestrator ? t.map.orchestrator : '')}</small>
                </li>
              ))}
            </ul>
          ) : (
            <p className="muted">{wc.noHistory}</p>
          )}
        </section>

        {wakeStatus && <p className="world-card-notice" role="status">{wakeStatus}</p>}
        {building?.pendingRelocation && (
          <p className="world-card-notice" role="status">
            {wc.pendingMove(building.pendingRelocation.taskNumber)}
          </p>
        )}

        <div className="world-card-actions">
          {roleClass !== 'day_laborer' && agentId && (
            <>
              <button className="btn small ghost" type="button" onClick={() => onWakeAgent(agentId)}>
                {wc.wakeBtn}
              </button>
              <button className="btn small" type="button" onClick={() => onOpenAgent(agentId)}>
                {wc.openAgentWindow}
              </button>
            </>
          )}
          {building && canRelocate && !building.pendingRelocation && (
            <button className="btn small ghost" type="button" onClick={() => onStartRelocate(building)}>
              {wc.relocateBtn}
            </button>
          )}
        </div>
      </div>
    </aside>
  );
}

/* The share the card says: the snapshot's, else, from a snapshot that gives none, what the building's fill leaves used. */
function shareOf(subscription: WorldLiveSubscription | null, building: CityBuilding): PlanShare {
  const left = Math.max(0, Math.min(1, subscription?.fullness ?? building.fullness ?? 0));
  return subscription?.share ?? { group: null, used: 1 - left, reached: false, readAt: null };
}

/* Whether the plan's card shows limits for it: a plan that works, not an API key. */
const showsShare = (subscription: WorldLiveSubscription | null) => !subscription || (subscription.kind !== 'api_key' && subscription.active);

/* The card's badge says the same share, where its limits show one. */
const badgeOf = (subscription: WorldLiveSubscription | null, share: PlanShare) =>
  showsShare(subscription) && share.used !== null ? `${percent(share.used)}%` : undefined;

/* The share in words: used, with how long ago it was read where it is no longer current; without a share, that the limit
   is reached or that nothing is read yet. */
function ShareWords({ share }: { share: PlanShare }) {
  const t = useT();
  const now = useNow();
  if (share.used === null) return share.reached ? <span className="limit-held">{t.cards.limitUntil(null)}</span> : <>{t.subs.noReading}</>;
  const used = <><bdi dir="ltr">{`${percent(share.used)}%`}</bdi> {t.cards.used}</>;
  return share.readAt ? <Phrase words={t.subs.usedAgo} values={[used, <Age at={share.readAt} now={now} />]} /> : used;
}

/* The marks of that bar: those of its share, and pink while the plan or its group is at its limit, though the share it
   last read is lower (#2347). */
const shareMark = (used: number, reached: boolean) => (reached ? ' max' : fullness(used));

/* The bar of the list and the plan's card, with how much is used. */
function ShareBar({ share: { used, reached } }: { share: PlanShare }) {
  if (used === null) return null;
  const pct = percent(used);
  return (
    <span className={`bar${shareMark(used, reached)}`} data-testid="world-sub-bar" role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100}>
      <i style={{ width: `${pct}%` }} />
    </span>
  );
}

/* The refusal in words where the share does not show it, as the plan's card says it. */
function HeldNote({ share, resetsAt }: { share: PlanShare; resetsAt: string | null }) {
  const t = useT();
  const { language } = useLanguage();
  const now = useNow();
  if (!share.reached || share.used === null || share.used >= 1) return null;
  const said = untilReset(t, language, resetsAt, now, left => t.subs.limitReached(left));
  return <p className="limit-held" title={said.title}>{said.words}</p>;
}

/* What the plan has used, in the one measure of the list and the plan's card: the share of the window that speaks for it,
   under the name of its model group. Nothing for a plan that does not work. */
function PlanShareSection({ subscription, share }: { subscription: WorldLiveSubscription | null; share: PlanShare }) {
  const t = useT();
  if (subscription?.kind === 'api_key') return <section className="world-card-section"><p className="muted">{t.subs.noPlanLimits}</p></section>;
  if (!showsShare(subscription)) return null;
  const words = <strong data-testid="world-sub-remaining"><ShareWords share={share} /></strong>;
  return (
    <section className="world-card-section">
      <div className="world-metric-row">
        <span><Phrase words={t.subs.groupShare} values={[<bdi dir="auto">{share.group ?? t.subs.limits}</bdi>, words]} /></span>
      </div>
      <ShareBar share={share} />
      <HeldNote share={share} resetsAt={subscription?.resetsAt ?? null} />
    </section>
  );
}

/* When the plan fills again, in the one form of a reset, its exact time in the tooltip. */
function NextRefill({ at }: { at: string | null }) {
  const t = useT();
  const { language } = useLanguage();
  const now = useNow();
  return (
    <dd data-testid="world-sub-reset">
      {at ? <span title={clock(language, at)!}><ResetWords at={at} now={now} /></span> : t.skins.worldCard.noResetTime}
    </dd>
  );
}

/* The employees of the plan as its card lists them, else, from a snapshot without the list, those on it on the map. Only
   those who stand on the map open their card there. */
function PlanUsers({ subscription, snapshot, onSelectAgent }: { subscription: WorldLiveSubscription | null; snapshot: WorldLiveSnapshot; onSelectAgent: (agentId: string) => void }) {
  const t = useT();
  const wc = t.skins.worldCard;
  const onMap = new Map([snapshot.orchestrator, ...snapshot.agents].flatMap(a => (a ? [[a.id, a] as const] : [])));
  const users = subscription?.agents ?? [...onMap.values()].filter(a => a.subscriptionId === subscription?.id);

  return (
    <section className="world-card-section">
      <h4>{wc.whoWorksHere} ({users.length})</h4>
      {users.length > 0 ? (
        <ul className="world-card-list">
          {users.map(({ id, name }) => {
            const there = onMap.get(id);
            return (
              <li key={id}>
                {there ? <button className="world-link-btn" type="button" onClick={() => onSelectAgent(id)}>{name}</button> : <span>{name}</span>}
                {there && <small className="muted">{wc.levelShort(there.level)}</small>}
              </li>
            );
          })}
        </ul>
      ) : (
        <p className="muted">{wc.noAgentsAssigned}</p>
      )}
    </section>
  );
}

/* Granary or Well -> Subscription side card: the share used, next refill time, and agents working on it. */
function SubscriptionSideCard({
  subscription,
  building,
  snapshot,
  canRelocate,
  onClose,
  onSelectAgent,
  onStartRelocate,
  onOpenTab,
}: {
  subscription: WorldLiveSubscription | null;
  building: CityBuilding;
  snapshot: WorldLiveSnapshot;
  canRelocate: boolean;
  onClose: () => void;
  onSelectAgent: (agentId: string) => void;
  onStartRelocate: (building: CityBuilding) => void;
  onOpenTab?: (tab: 'subscriptions' | 'machines') => void;
}) {
  const t = useT();
  const wc = t.skins.worldCard;
  const label = subscription?.label ?? building.label;
  const share = shareOf(subscription, building);

  return (
    <aside className="dv-drawer world-card" data-testid="world-side-card" data-card-kind="subscription" aria-label={label}>
      <CardHeader
        title={label}
        subtitle={subscription ? `${PROVIDER_NAMES[subscription.provider]} · ${subscription.kind === 'api_key' ? t.subs.pay.api_key : t.subs.pay.personal}` : undefined}
        badge={badgeOf(subscription, share)}
        onClose={onClose}
      />
      <div className="dv-drawer-b world-card-body">
        <PlanShareSection subscription={subscription} share={share} />

        <dl className="world-card-grid">
          <div>
            <dt>{wc.resetsAt}</dt>
            <NextRefill at={subscription?.resetsAt ?? null} />
          </div>
          <div>
            <dt>{wc.connection}</dt>
            <dd>{subscription?.active ? wc.online : subscription?.status ?? '-'}</dd>
          </div>
        </dl>

        <PlanUsers subscription={subscription} snapshot={snapshot} onSelectAgent={onSelectAgent} />

        <div className="world-card-actions">
          {onOpenTab && (
            <button className="btn small" type="button" onClick={() => onOpenTab('subscriptions')}>
              {wc.openSubscriptions}
            </button>
          )}
          {canRelocate && !building.pendingRelocation && (
            <button className="btn small ghost" type="button" onClick={() => onStartRelocate(building)}>
              {wc.relocateBtn}
            </button>
          )}
        </div>
      </div>
    </aside>
  );
}

/* District Hub -> Machine side card: online status, load/hardware, and agents running on this machine. */
function MachineSideCard({
  machine,
  building,
  snapshot,
  canRelocate,
  onClose,
  onSelectAgent,
  onStartRelocate,
  onOpenTab,
}: {
  machine: WorldLiveMachine | null;
  building: CityBuilding;
  snapshot: WorldLiveSnapshot;
  canRelocate: boolean;
  onClose: () => void;
  onSelectAgent: (agentId: string) => void;
  onStartRelocate: (building: CityBuilding) => void;
  onOpenTab?: (tab: 'subscriptions' | 'machines') => void;
}) {
  const t = useT();
  const wc = t.skins.worldCard;
  const hostname = machine?.hostname ?? building.label;
  const hosted = snapshot.agents.filter(a => a.machineId === machine?.id);
  const working = hosted.filter(a => a.liveState === 'working').length;
  const loadRatio = hosted.length > 0 ? Math.max(0, Math.min(1, working / hosted.length)) : 0;
  const loadPct = Math.round(loadRatio * 100);

  return (
    <aside className="dv-drawer world-card" data-testid="world-side-card" data-card-kind="machine" aria-label={hostname}>
      <CardHeader
        title={hostname}
        subtitle={machine ? `${machine.cores ?? '-'} CPU · ${formatRam(machine.memory)}` : undefined}
        badge={machine?.online ? wc.online : wc.offline}
        onClose={onClose}
      />
      <div className="dv-drawer-b world-card-body">
        <section className="world-card-section">
          <div className="world-metric-row">
            <span>{wc.load}</span>
            <strong data-testid="world-machine-load">{working}/{hosted.length} ({loadPct}%)</strong>
          </div>
          <Bar used={loadRatio} />
        </section>

        <dl className="world-card-grid">
          <div>
            <dt>{wc.connection}</dt>
            <dd>{machine?.online ? wc.online : wc.offline}</dd>
          </div>
          <div>
            <dt>{wc.specs}</dt>
            <dd>{machine ? `${machine.cores ?? '-'} CPU / ${formatRam(machine.memory)}` : '-'}</dd>
          </div>
        </dl>

        <section className="world-card-section">
          <h4>{wc.agentsOnMachine} ({hosted.length})</h4>
          {hosted.length > 0 ? (
            <ul className="world-card-list">
              {hosted.map(a => (
                <li key={a.id}>
                  <button className="world-link-btn" type="button" onClick={() => onSelectAgent(a.id)}>
                    {a.name}
                  </button>
                  <small className="muted">{wc.liveStates[a.liveState ?? 'idle']}</small>
                </li>
              ))}
            </ul>
          ) : (
            <p className="muted">{wc.noAgentsAssigned}</p>
          )}
        </section>

        <div className="world-card-actions">
          {onOpenTab && (
            <button className="btn small" type="button" onClick={() => onOpenTab('machines')}>
              {wc.openMachines}
            </button>
          )}
          {canRelocate && !building.pendingRelocation && (
            <button className="btn small ghost" type="button" onClick={() => onStartRelocate(building)}>
              {wc.relocateBtn}
            </button>
          )}
        </div>
      </div>
    </aside>
  );
}

/* Goal Monument -> Goal side card: progress, subgoals, and link to GoalPanel. */
function GoalSideCard({
  goal,
  building,
  canRelocate,
  onClose,
  onStartRelocate,
  onOpenGoal,
}: {
  goal: WorldLiveGoal | null;
  building: CityBuilding;
  canRelocate: boolean;
  onClose: () => void;
  onStartRelocate: (building: CityBuilding) => void;
  onOpenGoal?: (goalId: string) => void;
}) {
  const t = useT();
  const wc = t.skins.worldCard;
  const title = goal ? `#${goal.number} ${goal.title}` : building.label;
  const progressRatio = Math.max(0, Math.min(1, goal?.progress ?? building.progress ?? 0));
  const pct = Math.round(progressRatio * 100);
  const subgoals = goal?.childGoals ?? [];

  return (
    <aside className="dv-drawer world-card" data-testid="world-side-card" data-card-kind="goal" aria-label={title}>
      <CardHeader
        title={title}
        subtitle={goal?.targetValue != null ? `${goal.currentValue ?? 0} / ${goal.targetValue} ${goal.unit}`.trim() : undefined}
        badge={goal?.reached ? wc.goalReached : wc.goalActive}
        onClose={onClose}
      />
      <div className="dv-drawer-b world-card-body">
        <section className="world-card-section">
          <div className="world-metric-row">
            <span>{wc.goalProgress}</span>
            <strong data-testid="world-goal-progress">{pct}%</strong>
          </div>
          <Bar used={progressRatio} />
          {goal && (
            <p className="muted world-card-sub">
              {wc.acceptedTasks}: {goal.tasksDone}/{goal.tasksTotal}
              {goal.childGoalsTotal > 0 ? ` · ${wc.subgoals}: ${goal.childGoalsReached}/${goal.childGoalsTotal}` : ''}
            </p>
          )}
        </section>

        <section className="world-card-section">
          <h4>{wc.subgoals}</h4>
          {subgoals.length > 0 ? (
            <ul className="world-card-list">
              {subgoals.map(sub => (
                <li key={sub.id}>
                  <button className="world-link-btn" type="button" onClick={() => onOpenGoal?.(sub.id)}>
                    #{sub.number} {sub.title}
                  </button>
                  <small className="muted">{sub.status === 'reached' ? wc.goalReached : wc.goalActive}</small>
                </li>
              ))}
            </ul>
          ) : (
            <p className="muted">{wc.noSubgoals}</p>
          )}
        </section>

        <div className="world-card-actions">
          {goal && onOpenGoal && (
            <button className="btn small" type="button" onClick={() => onOpenGoal(goal.id)}>
              {wc.openGoalPanel}
            </button>
          )}
          {canRelocate && !building.pendingRelocation && (
            <button className="btn small ghost" type="button" onClick={() => onStartRelocate(building)}>
              {wc.relocateBtn}
            </button>
          )}
        </div>
      </div>
    </aside>
  );
}

/* Statue -> Department progress side card: completed tasks count & entry into Department Mode. */
function StatueSideCard({
  department,
  building,
  onClose,
  onSelectDepartment,
}: {
  department: WorldLiveDepartment | null;
  building: CityBuilding;
  onClose: () => void;
  onSelectDepartment: (departmentId: string) => void;
}) {
  const t = useT();
  const wc = t.skins.worldCard;
  const title = department?.name ?? building.label;
  const accepted = department?.acceptedTasks ?? building.acceptedTasks ?? 0;

  return (
    <aside className="dv-drawer world-card" data-testid="world-side-card" data-card-kind="statue" aria-label={title}>
      <CardHeader
        title={title}
        subtitle={wc.statueTitle}
        badge={wc.statueProgress(building.stage, building.maxStage)}
        onClose={onClose}
      />
      <div className="dv-drawer-b world-card-body">
        <p data-testid="world-statue-tasks"><strong>{wc.statueTasksDone(accepted)}</strong></p>
        <Bar used={Math.max(0, Math.min(1, building.stage / Math.max(1, building.maxStage)))} />
        <div className="world-card-actions">
          {department && (
            <button className="btn small" type="button" onClick={() => onSelectDepartment(department.id)}>
              {wc.openDeptMode}
            </button>
          )}
        </div>
      </div>
    </aside>
  );
}

/* Palace / Tent -> Orchestrator side card with residence stage, simple quick chat and full Orchestrator window button. */
function OrchestratorSideCard({
  org,
  snapshot,
  building,
  canOpen,
  onClose,
  onOpenOrchestrator,
}: {
  org: Org;
  snapshot: WorldLiveSnapshot;
  building?: CityBuilding;
  canOpen: boolean;
  onClose: () => void;
  onOpenOrchestrator: () => void;
}) {
  const t = useT();
  const wc = t.skins.worldCard;
  const orch = snapshot.orchestrator;
  const title = orch?.name ?? org.orchestrator?.name ?? t.map.orchestrator;
  const stage = building?.stage ?? snapshot.company.residenceStage;
  const maxStage = building?.maxStage ?? 5;

  return (
    <aside className="dv-drawer world-card" data-testid="world-side-card" data-card-kind="orchestrator" aria-label={title}>
      <CardHeader
        title={title}
        subtitle={wc.residenceStage(stage, maxStage)}
        badge={`${org.agents.working}/${org.agents.total}`}
        onClose={onClose}
      />
      <div className="dv-drawer-b world-card-body">
        <dl className="world-card-grid">
          <div>
            <dt>{wc.companyAccepted}</dt>
            <dd>{snapshot.company.acceptedTasksTotal}</dd>
          </div>
          <div>
            <dt>{wc.workingAgents}</dt>
            <dd>{org.agents.working} / {org.agents.total}</dd>
          </div>
        </dl>

        {canOpen && (
          <div className="world-card-actions">
            <button className="btn small" type="button" onClick={onOpenOrchestrator}>
              {wc.openOrchestratorWindow}
            </button>
          </div>
        )}
      </div>
    </aside>
  );
}

type HierMember = Readonly<{
  id: string;
  name: string;
  roleClass: NonNullable<WorldLiveAgent['roleClass']>;
  liveState: NonNullable<WorldLiveAgent['liveState']>;
  level: number;
  provider: ProviderId | null;
  turnkey: boolean;
  teamId: string | null;
  roleId: string | null;
  currentTask: WorldLiveAgent['currentTask'];
  orgEmp: Employee | null;
}>;

type HierGroup = Readonly<{
  key: string;
  title: string;
  badge?: string;
  isGate?: boolean;
  members: readonly HierMember[];
}>;

function statusDotTone(state: NonNullable<WorldLiveAgent['liveState']>, isOn: boolean): 'work' | 'wait' | 'warn' | 'idle' {
  if (!isOn) return 'idle';
  if (state === 'working' || state === 'upgrading_home') return 'work';
  if (state === 'waiting_human') return 'wait';
  if (state === 'exhausted' || state === 'turn_failed') return 'warn';
  return 'idle';
}

function roadLinkLabel(kind: DepartmentWorkLinkKind, wc: ReturnType<typeof useT>['skins']['worldCard']): string {
  if (kind === 'handoff') return wc.legendHandoff;
  if (kind === 'statue') return wc.legendStatue;
  return wc.legendOneShot;
}

/* Static Hornhoof-style department hierarchy graph rendered directly inside the side card
   (chamfered frames, orthogonal bus lines and junction dots, zero animation):
   Head -> Responsible people -> Sub-departments/Products -> Sub-units/Teams -> Role groups. */
function DepartmentHierarchyGraph({
  orgDept,
  deptAgents,
  roleCode,
  deptTitle,
  canGive,
  switched,
  switchErr,
  onSelectAgent,
  onToggleAgent,
}: {
  orgDept: Department | null;
  deptAgents: readonly WorldLiveAgent[];
  roleCode: string;
  deptTitle: string;
  canGive: boolean;
  switched: Record<string, boolean>;
  switchErr: string | null;
  onSelectAgent: (agentId: string) => void;
  onToggleAgent: (agentId: string, nextOn: boolean) => void;
}) {
  const t = useT();
  const wc = t.skins.worldCard;
  const { language } = useLanguage();

  const orgById = new Map((orgDept?.employees ?? []).map(e => [e.id, e]));
  const membersMap = new Map<string, HierMember>();

  for (const a of deptAgents) {
    const orgEmp = orgById.get(a.id) ?? null;
    membersMap.set(a.id, {
      id: a.id,
      name: a.name,
      roleClass: a.roleClass ?? (orgEmp?.kind === 'head' ? 'head' : orgEmp?.turnkey ? 'turnkey' : 'executor'),
      liveState: a.liveState ?? (orgEmp?.status === 'working' ? 'working' : 'idle'),
      level: a.level,
      provider: (a.provider ?? orgEmp?.provider ?? null) as ProviderId | null,
      turnkey: Boolean(a.isTurnkey || orgEmp?.turnkey),
      teamId: orgEmp?.teamId ?? null,
      roleId: orgEmp?.roleId ?? a.roleKey ?? null,
      currentTask: a.currentTask ?? (orgEmp?.task ? { id: orgEmp.task.id, number: orgEmp.task.number, title: orgEmp.task.title, goalId: null } : null),
      orgEmp,
    });
  }

  for (const e of orgDept?.employees ?? []) {
    if (membersMap.has(e.id)) continue;
    membersMap.set(e.id, {
      id: e.id,
      name: e.name,
      roleClass: e.kind === 'head' ? 'head' : e.turnkey ? 'turnkey' : 'executor',
      liveState: e.status === 'working' ? 'working' : e.status === 'waiting' ? 'waiting_human' : 'idle',
      level: 1,
      provider: e.provider ?? null,
      turnkey: Boolean(e.turnkey),
      teamId: e.teamId ?? null,
      roleId: e.roleId ?? null,
      currentTask: e.task ? { id: e.task.id, number: e.task.number, title: e.task.title, goalId: null } : null,
      orgEmp: e,
    });
  }

  const allMembers = [...membersMap.values()];
  const head = allMembers.find(m => m.orgEmp?.kind === 'head' || m.roleClass === 'head') ?? null;
  const nonHead = allMembers.filter(m => m.id !== head?.id);
  const products = orgDept?.products ?? [];
  const teams = orgDept?.teams ?? [];
  const people = orgDept?.people ?? [];

  const groups: HierGroup[] = [];
  const assignedIds = new Set<string>();

  for (const tm of teams) {
    const teamMembers = nonHead.filter(m => m.teamId === tm.id);
    for (const m of teamMembers) assignedIds.add(m.id);
    groups.push({
      key: `team:${tm.id}`,
      title: tm.name,
      badge: tm.turnkey ? wc.deptTurnkeyBadge : undefined,
      members: teamMembers,
    });
  }

  const loose = nonHead.filter(m => !assignedIds.has(m.id));
  const roles = orgDept?.roles ?? [];
  const matchedByRole = new Set<string>();
  for (const r of roles) {
    const roleMembers = loose.filter(m => m.roleId === r.id);
    if (roleMembers.length === 0) continue;
    for (const m of roleMembers) matchedByRole.add(m.id);
    groups.push({
      key: `role:${r.id}`,
      title: say(r.title, language),
      isGate: r.gate !== null || r.schema === 'final_check',
      members: roleMembers,
    });
  }

  const ungrouped = loose.filter(m => !matchedByRole.has(m.id));
  const fallbackBuckets: Array<{
    key: string;
    title: string;
    badge?: string;
    isGate?: boolean;
    predicate: (m: HierMember) => boolean;
  }> = [
    { key: 'cls:turnkey', title: wc.deptGroupTurnkey, badge: wc.deptTurnkeyBadge, predicate: m => m.roleClass === 'turnkey' || m.turnkey },
    { key: 'cls:executor', title: wc.deptGroupExecutors, predicate: m => m.roleClass === 'executor' && !m.turnkey },
    { key: 'cls:checker', title: wc.deptGroupCheckers, isGate: true, predicate: m => m.roleClass === 'checker' },
    { key: 'cls:helper', title: wc.deptGroupHelpers, predicate: m => m.roleClass === 'day_laborer' },
  ];
  const bucketedIds = new Set<string>();
  for (const b of fallbackBuckets) {
    const matched = ungrouped.filter(m => !bucketedIds.has(m.id) && b.predicate(m));
    if (matched.length === 0) continue;
    for (const m of matched) bucketedIds.add(m.id);
    groups.push({ key: b.key, title: b.title, badge: b.badge, isGate: b.isGate, members: matched });
  }
  const rest = ungrouped.filter(m => !bucketedIds.has(m.id));
  if (rest.length > 0) {
    groups.push({ key: 'cls:other', title: t.dept.others, members: rest });
  }

  const headIsOn = head ? (switched[head.id] ?? (head.orgEmp ? head.orgEmp.status !== 'off' : true)) : false;
  const hasBranches = products.length > 0 || groups.length > 0;

  return (
    <section className="world-card-section world-hierarchy" data-testid="world-dept-hierarchy" aria-label={wc.deptHierarchy}>
      <div className="world-hier-sec-head">
        <h4>{wc.deptHierarchy}</h4>
        <small className="muted">{allMembers.length}</small>
      </div>
      {switchErr && <p className="alert" role="alert">{switchErr}</p>}

      <div className="world-hier-graph">
        {/* Top node: Department Head in chamfered Hornhoof frame */}
        <div className="world-hier-root">
          <Edge cut={10} corner className="world-hier-head">
            {head ? (
              <div className="world-hier-head-in">
                <div className="world-hier-meta-row">
                  <WorkerMark kind={employeeKind(head.turnkey)} decorative />
                  <span className="world-hier-role">{roleCode ? `${roleCode} · ${wc.roleClasses.head}` : wc.roleClasses.head}</span>
                  <ProviderMark provider={head.provider} />
                  {head.orgEmp && canGive && (
                    <input
                      type="checkbox"
                      className="sw"
                      checked={headIsOn}
                      aria-label={head.name}
                      onChange={ev => onToggleAgent(head.id, ev.target.checked)}
                    />
                  )}
                </div>
                <div className="world-hier-title-row">
                  <span className={`world-hier-dot ${statusDotTone(head.liveState, headIsOn)}`} aria-hidden="true" />
                  <button className="world-hier-name-btn" type="button" onClick={() => onSelectAgent(head.id)}>
                    {head.name}
                  </button>
                  <span className="world-hier-lv">{wc.levelShort(head.level)}</span>
                </div>
                <div className="world-hier-sub muted">
                  {wc.liveStates[head.liveState]}
                  {head.currentTask ? ` · #${head.currentTask.number} ${head.currentTask.title}` : ''}
                </div>
              </div>
            ) : (
              <div className="world-hier-head-in">
                <span className="world-hier-role">{roleCode ? `${roleCode} · ${deptTitle}` : deptTitle}</span>
                <span className="muted">{wc.deptNoHead}</span>
              </div>
            )}
          </Edge>

          {/* Responsible people branch connected off the head node */}
          {people.length > 0 && (
            <div className="world-hier-people-branch" data-testid="world-dept-people">
              <span className="world-hier-branch-label">{wc.deptResponsible}</span>
              <ul className="world-hier-people-list">
                {people.map(p => (
                  <li key={p.id}>
                    <Edge cut={6} className="world-hier-person">
                      <span className="world-hier-person-in">
                        <PersonIcon label={t.map.person} />
                        <span className="world-hier-person-text">
                          <b>{p.name}</b>
                          {p.title && <small className="muted">{p.title}</small>}
                        </span>
                      </span>
                    </Edge>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>

        {/* Static orthogonal trunk + via junction + framed branches */}
        {hasBranches && (
          <div className="world-hier-trunk">
            <span className="world-hier-via" aria-hidden="true" />
            <div className="world-hier-branches">
              {/* Sub-departments / Products branch */}
              {products.length > 0 && (
                <div className="world-hier-branch-item" data-testid="world-dept-subdepts">
                  <Edge cut={8} corner className="world-hier-frame">
                    <div className="world-hier-frame-head">
                      <span className="world-hier-frame-title">{wc.deptSubdepts}</span>
                      <span className="world-hier-count">{products.length}</span>
                    </div>
                    <ul className="world-hier-subdept-grid">
                      {products.map(prod => (
                        <li key={prod.id}>
                          <Edge cut={6} className="world-hier-subdept">
                            <span className="world-hier-subdept-in">
                              <b>{prod.name}</b>
                              {prod.repository?.branch && <small className="muted">{prod.repository.branch}</small>}
                            </span>
                          </Edge>
                        </li>
                      ))}
                    </ul>
                  </Edge>
                </div>
              )}

              {/* Sub-unit teams & role frames with chamfered member nodes */}
              {groups.map(group => (
                <div key={group.key} className="world-hier-branch-item" data-hier-group={group.key}>
                  <Edge cut={8} corner className={`world-hier-frame${group.isGate ? ' gate' : ''}`}>
                    <div className="world-hier-frame-head">
                      <span className="world-hier-frame-title">{group.title}</span>
                      <span className="world-hier-frame-tags">
                        {group.badge && <span className="world-card-badge">{group.badge}</span>}
                        <span className="world-hier-count">{group.members.length}</span>
                      </span>
                    </div>
                    {group.members.length > 0 ? (
                      <ul className="world-hier-members">
                        {group.members.map(m => {
                          const isOn = switched[m.id] ?? (m.orgEmp ? m.orgEmp.status !== 'off' : true);
                          return (
                            <li key={m.id}>
                              <Edge cut={6} className={`world-hier-member${isOn ? '' : ' off'}`}>
                                <div className="world-hier-member-in">
                                  <div className="world-hier-member-row">
                                    <span className={`world-hier-dot ${statusDotTone(m.liveState, isOn)}`} aria-hidden="true" />
                                    <WorkerMark kind={employeeKind(m.turnkey)} decorative />
                                    <button className="world-hier-name-btn" type="button" onClick={() => onSelectAgent(m.id)}>
                                      {m.name}
                                    </button>
                                    <ProviderMark provider={m.provider} />
                                    <span className="world-hier-lv">
                                      {m.roleClass === 'day_laborer' ? '-' : wc.levelShort(m.level)}
                                    </span>
                                    {m.orgEmp && canGive && (
                                      <input
                                        type="checkbox"
                                        className="sw"
                                        checked={isOn}
                                        aria-label={m.name}
                                        onChange={ev => onToggleAgent(m.id, ev.target.checked)}
                                      />
                                    )}
                                  </div>
                                  {m.currentTask && (
                                    <div className="world-hier-member-task muted">
                                      #{m.currentTask.number} {m.currentTask.title}
                                    </div>
                                  )}
                                </div>
                              </Edge>
                            </li>
                          );
                        })}
                      </ul>
                    ) : (
                      <p className="muted world-hier-empty">{wc.noAgentsAssigned}</p>
                    )}
                  </Edge>
                </div>
              ))}
            </div>
          </div>
        )}
      </div>
    </section>
  );
}

/* Department Building -> Department Mode side card preserving every existing department capability on the city map. */
function DepartmentModeCard({
  me,
  org,
  worldDept,
  orgDept,
  snapshot,
  focus,
  onClose,
  onSelectAgent,
  onOpenTask,
  onOpenTracker,
  onHire,
}: {
  me: Me;
  org: Org;
  worldDept: WorldLiveDepartment | null;
  orgDept: Department | null;
  snapshot: WorldLiveSnapshot;
  focus: DepartmentFocusSpec | null;
  onClose: () => void;
  onSelectAgent: (agentId: string) => void;
  onOpenTask?: (taskId: string) => void;
  onOpenTracker?: (departmentId: string) => void;
  onHire?: (dept: Department) => void;
}) {
  const t = useT();
  const wc = t.skins.worldCard;
  const id = useId();
  const [tab, setTab] = useState<'overview' | 'manage'>('overview');
  const [hiring, setHiring] = useState(false);
  const [switchErr, setSwitchErr] = useState<string | null>(null);
  const [switched, setSwitched] = useState<Record<string, boolean>>({});

  const deptId = orgDept?.id ?? worldDept?.id ?? '';
  const title = orgDept ? deptLabel(t, orgDept) : (worldDept?.name ?? deptId);
  const roleCode = orgDept?.roleCode ?? worldDept?.roleCode ?? '';
  const deptAgents = snapshot.agents.filter(a => a.departmentId === deptId);
  const activeTasks = deptAgents.filter(a => a.currentTask !== null).map(a => ({ agent: a, task: a.currentTask! }));
  const company = me.person.scopeKind === 'company';
  const runs = company || (orgDept ? orgDept.people.some(p => p.id === me.person.id) : false);
  const canGive = company || runs;

  async function toggleAgent(agentId: string, nextOn: boolean) {
    setSwitchErr(null);
    setSwitched(prev => ({ ...prev, [agentId]: nextOn }));
    try {
      await api.patch(`/api/agents/${encodeURIComponent(agentId)}`, { on: nextOn });
    } catch (err) {
      setSwitched(prev => {
        const copy = { ...prev };
        delete copy[agentId];
        return copy;
      });
      setSwitchErr(errorText(t, err));
    }
  }

  return (
    <aside
      className="dv-drawer world-card world-dept-card"
      data-testid="world-side-card"
      data-card-kind="department"
      aria-label={title}
    >
      <CardHeader
        title={title}
        subtitle={`${roleCode} · ${wc.acceptedTasks}: ${worldDept?.acceptedTasks ?? 0}`}
        badge={wc.deptModeBadge}
        badgeColor={focus?.bannerColor}
        onClose={onClose}
      />

      <div className="world-card-tabs" role="tablist">
        <button
          type="button"
          role="tab"
          aria-selected={tab === 'overview'}
          className={`btn small ghost${tab === 'overview' ? ' on' : ''}`}
          onClick={() => setTab('overview')}
        >
          {wc.deptTabOverview}
        </button>
        {orgDept && (
          <button
            type="button"
            role="tab"
            aria-selected={tab === 'manage'}
            className={`btn small ghost${tab === 'manage' ? ' on' : ''}`}
            onClick={() => setTab('manage')}
          >
            {wc.deptTabManage}
          </button>
        )}
      </div>

      <div className="dv-drawer-b world-card-body">
        {hiring && orgDept && (
          <StaffCard
            department={{ id: orgDept.id, name: title }}
            onDone={() => setHiring(false)}
            onHide={() => setHiring(false)}
          />
        )}

        {tab === 'overview' && (
          <>
            <DepartmentHierarchyGraph
              orgDept={orgDept}
              deptAgents={deptAgents}
              roleCode={roleCode}
              deptTitle={title}
              canGive={canGive}
              switched={switched}
              switchErr={switchErr}
              onSelectAgent={onSelectAgent}
              onToggleAgent={(agentId, nextOn) => void toggleAgent(agentId, nextOn)}
            />

            {focus && (
              <section className="world-card-section" data-testid="world-dept-workpaths">
                <h4>{wc.deptWorkPaths} ({focus.links.length})</h4>
                {focus.links.length > 0 ? (
                  <ul className="world-legend-list">
                    {focus.links.map(link => (
                      <li key={link.id}>
                        <span
                          className={`world-legend-swatch${link.kind === 'one_shot' ? ' dashed' : ''}`}
                          style={
                            link.kind === 'one_shot'
                              ? { borderColor: '#D49B38' }
                              : { backgroundColor: focus.bannerColor }
                          }
                        />
                        <span>
                          {roadLinkLabel(link.kind, wc)}
                          <small className="muted"> · {link.fromLabel} -&gt; {link.toLabel}</small>
                        </span>
                      </li>
                    ))}
                  </ul>
                ) : (
                  <p className="muted">{wc.deptNoRoadRoutes}</p>
                )}
                {focus.highlightedResidentIds.size > 0 && (
                  <p className="muted world-card-sub">{wc.deptHighlightedResidents(focus.highlightedResidentIds.size)}</p>
                )}
              </section>
            )}

            <section className="world-card-section">
              <h4>{wc.deptActiveTasks} ({activeTasks.length})</h4>
              {activeTasks.length > 0 ? (
                <ul className="world-card-list">
                  {activeTasks.map(({ agent, task }) => (
                    <li key={`${agent.id}-${task.id}`}>
                      <button className="world-task-pill" type="button" onClick={() => onOpenTask?.(task.id)}>
                        <strong>#{task.number}</strong> {task.title}
                        <small className="muted"> ({agent.name})</small>
                      </button>
                    </li>
                  ))}
                </ul>
              ) : (
                <p className="muted">{wc.deptNoActiveTasks}</p>
              )}
            </section>

            <section className="world-card-section">
              <h4>{wc.deptPipeline}</h4>
              {orgDept?.pipelines && orgDept.pipelines.length > 0 ? (
                <div className="world-pipeline-list">
                  {orgDept.pipelines.map(pipe => (
                    <div key={pipe.id} className="world-pipeline-block">
                      <strong>{pipe.name}</strong>
                      <ol className="world-stage-list">
                        {pipe.stages.map(st => (
                          <li key={st.id}>
                            <span>{st.name}</span>
                            {st.oneShot && <OneShotMarks stage={st.oneShot} calls={orgDept.calls} />}
                          </li>
                        ))}
                      </ol>
                    </div>
                  ))}
                </div>
              ) : (
                <p className="muted">{wc.deptNoPipeline}</p>
              )}
            </section>
          </>
        )}

        {tab === 'manage' && orgDept && (
          <>
            <DeptSubUnits department={orgDept} company={runs} />
            {canGive && (
              <ApprovalPolicy
                departmentId={orgDept.id}
                ownerPersonId={orgDept.people[0]?.id ?? org.people[0]?.id ?? me.person.id}
              />
            )}
            <section aria-labelledby={`${id}-briefing`}>
              <h4 id={`${id}-briefing`}>{t.briefing.title}</h4>
              <BriefingPanel placeId={orgDept.id} />
            </section>
            {runs && <Repositories department={orgDept} />}
            <DeptBranchesIfKept department={orgDept} shown={runs} />
          </>
        )}

        <div className="world-card-actions">
          {onOpenTracker && deptId && (
            <button className="btn small ghost" type="button" onClick={() => onOpenTracker(deptId)}>
              {wc.openDeptTasks}
            </button>
          )}
          {runs && orgDept && (
            <button
              className="btn small"
              type="button"
              onClick={() => {
                if (company && onHire) onHire(orgDept);
                else setHiring(true);
              }}
            >
              {wc.hireIntoDept}
            </button>
          )}
        </div>
      </div>
    </aside>
  );
}

export function WorldSideCards({
  me,
  org,
  snapshot,
  selection,
  departmentFocus,
  residents,
  wakeStatus,
  canRelocateBuilding,
  onClose,
  onSelectAgent,
  onSelectDepartment,
  onWakeAgent,
  onStartRelocate,
  onOpenAgent,
  onOpenOrchestrator,
  onOpenTask,
  onOpenGoal,
  onOpenTracker,
  onOpenTab,
  onHire,
}: WorldSideCardsProps) {
  if (!selection) return null;

  if (selection.kind === 'agent') {
    const agent = snapshot.agents.find(a => a.id === selection.agentId) ?? null;
    const resident = selection.resident ?? residents.find(r => r.agentId === selection.agentId);
    return (
      <AgentSideCard
        agent={agent}
        resident={resident}
        building={selection.building}
        snapshot={snapshot}
        wakeStatus={wakeStatus}
        canRelocate={selection.building ? canRelocateBuilding(selection.building) : false}
        onClose={onClose}
        onSelectDepartment={onSelectDepartment}
        onWakeAgent={onWakeAgent}
        onStartRelocate={onStartRelocate}
        onOpenAgent={onOpenAgent}
        onOpenTask={onOpenTask}
      />
    );
  }

  if (selection.kind === 'subscription') {
    const sub = snapshot.subscriptions.find(s => s.id === selection.subscriptionId) ?? null;
    return (
      <SubscriptionSideCard
        subscription={sub}
        building={selection.building}
        snapshot={snapshot}
        canRelocate={canRelocateBuilding(selection.building)}
        onClose={onClose}
        onSelectAgent={onSelectAgent}
        onStartRelocate={onStartRelocate}
        onOpenTab={onOpenTab}
      />
    );
  }

  if (selection.kind === 'machine') {
    const machine = snapshot.machines.find(m => m.id === selection.machineId) ?? null;
    return (
      <MachineSideCard
        machine={machine}
        building={selection.building}
        snapshot={snapshot}
        canRelocate={canRelocateBuilding(selection.building)}
        onClose={onClose}
        onSelectAgent={onSelectAgent}
        onStartRelocate={onStartRelocate}
        onOpenTab={onOpenTab}
      />
    );
  }

  if (selection.kind === 'goal') {
    const goal = snapshot.goals.find(g => g.id === selection.goalId) ?? null;
    return (
      <GoalSideCard
        goal={goal}
        building={selection.building}
        canRelocate={canRelocateBuilding(selection.building)}
        onClose={onClose}
        onStartRelocate={onStartRelocate}
        onOpenGoal={onOpenGoal}
      />
    );
  }

  if (selection.kind === 'statue') {
    const dept = snapshot.departments.find(d => d.id === selection.departmentId) ?? null;
    return (
      <StatueSideCard
        department={dept}
        building={selection.building}
        onClose={onClose}
        onSelectDepartment={onSelectDepartment}
      />
    );
  }

  if (selection.kind === 'orchestrator') {
    return (
      <OrchestratorSideCard
        org={org}
        snapshot={snapshot}
        building={selection.building}
        canOpen={me.person.scopeKind === 'company'}
        onClose={onClose}
        onOpenOrchestrator={onOpenOrchestrator}
      />
    );
  }

  const worldDept = snapshot.departments.find(d => d.id === selection.departmentId) ?? null;
  const orgDept = org.departments.find(d => d.id === selection.departmentId) ?? null;
  return (
    <DepartmentModeCard
      me={me}
      org={org}
      worldDept={worldDept}
      orgDept={orgDept}
      snapshot={snapshot}
      focus={departmentFocus}
      onClose={onClose}
      onSelectAgent={onSelectAgent}
      onOpenTask={onOpenTask}
      onOpenTracker={onOpenTracker}
      onHire={onHire}
    />
  );
}
