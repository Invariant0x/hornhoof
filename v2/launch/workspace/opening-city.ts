import {
  nextLevelProgress,
  residenceStageFromAcceptedTasks,
  type WorldLiveSnapshot,
} from '../../../packages/protocol/src/world';

export function openingCity(
  company: { id: string; name: string; template?: string },
  names: readonly string[],
  ruler: string,
): WorldLiveSnapshot {
  const departments = names.map((name, i) => ({
    id: company.id + '/department/' + i,
    name,
    templateKey: null,
    roleCode: '',
    acceptedTasks: 0,
    stage: 1,
    statues: [],
    oneShotCallsCount: 0,
    headAgentId: null,
  }));
  const residence = residenceStageFromAcceptedTasks(0, 5);
  return {
    generatedAt: new Date().toISOString(),
    company: {
      id: company.id,
      name: company.name,
      template: company.template || null,
      seed: company.id,
      worldMode: departments.length ? 'no_subscription' : 'empty_lot',
      acceptedTasksTotal: 0,
      residenceStage: residence.stage,
      residenceTierKey: residence.tierKey,
      allRestingNoSubscription: false,
      oneShotCallsTotal: 0,
      flophouseStage: 1,
    },
    orchestrator: {
      id: company.id + '/orchestrator',
      name: ruler,
      kind: 'orchestrator',
      roleKey: null,
      roleClass: 'ruler',
      departmentId: null,
      machineId: null,
      subscriptionId: null,
      provider: null,
      acceptedTasks: 0,
      level: 1,
      houseStage: 1,
      nextLevelRemaining: nextLevelProgress(0).remaining,
      liveState: 'idle',
      resting: false,
    },
    machines: [],
    departments,
    agents: [],
    subscriptions: [],
    goals: [],
    relocations: [],
    savedLayout: null,
    permissions: { canRelocateAny: false, relocatableDepartmentIds: [] },
  };
}
