/* A division groups departments one level deep, as many as it needs. It has no executors of its own: one project manager
   takes its tasks and hands them to the heads of its departments, along its pipelines, whose stages are those departments.
   Each department in it works as a department outside one does, with its own head, people, teams, turn, notebook and
   limits, and answers to its own responsible person, the department's named owner (ownerPersonId). A department in no
   division stands at the top of the company as before. This is what the company map, the game city and the letter path
   read of divisions; it lives apart from the message schemas, so the web takes it without the schema library (#2470). */

/* Where one stage of a division's pipeline leads: a hand-off forward, or a return to an earlier stage. */
export const DIVISION_LINK_KINDS = ['next', 'return'] as const;
export type DivisionLinkKind = (typeof DIVISION_LINK_KINDS)[number];

/* A stage of a division's pipeline is the work of one of its departments; a department may hold several stages. */
export type DivisionStage = Readonly<{ id: string; departmentId: string; name: string }>;

/* A link between two stages of one pipeline: work handed on, or sent back with a reason. Any number of them may leave a
   stage, which makes the branches. */
export type DivisionLink = Readonly<{ from: string; to: string; kind: DivisionLinkKind }>;

export type DivisionPipeline = Readonly<{
  id: string;
  name: string;
  isDefault: boolean;
  stages: readonly DivisionStage[];
  links: readonly DivisionLink[];
}>;

/* A division as the server gives it next to the company's departments, each of which names it as its divisionId. */
export type DivisionView = Readonly<{
  id: string;
  name: string;
  about: string;
  /* The division template it was made from, if any. */
  templateKey: string | null;
  /* The person who answers for the division's own level (its manager, pipelines and tasks), never for its departments. */
  ownerPersonId: string | null;
  /* The project manager: an employee of kind 'manager' that belongs to the division and to none of its departments. */
  managerAgentId: string | null;
  /* Its departments, in the order the division shows them. */
  departmentIds: readonly string[];
  pipelines: readonly DivisionPipeline[];
}>;

/* A line between two departments of a division, as the map and the city draw it. */
export type DepartmentLink = Readonly<{ from: string; to: string; kind: DivisionLinkKind }>;

/* The lines a pipeline draws between departments: one for each pair and kind, in the order its links first name them.
   A link between two stages of the same department stays inside that department and draws none. */
export function departmentLinks(pipeline: DivisionPipeline): DepartmentLink[] {
  const departmentOf = new Map(pipeline.stages.map(stage => [stage.id, stage.departmentId]));
  const lines = new Map<string, DepartmentLink>();
  for (const link of pipeline.links) {
    const from = departmentOf.get(link.from)!;
    const to = departmentOf.get(link.to)!;
    const key = `${from}\n${to}\n${link.kind}`;
    if (from !== to && !lines.has(key)) lines.set(key, { from, to, kind: link.kind });
  }
  return [...lines.values()];
}
