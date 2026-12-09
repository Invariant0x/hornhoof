import type { McpServer } from '@modelcontextprotocol/sdk/server/mcp.js';
import { z } from 'zod';
import type { Ctx } from '../../app.js';
import { ApiError } from '../../errors.js';
import { TaskReference } from '../tasks/external-wait.js';
import { taskByRef } from '../tasks/lookup.js';
import { wakeAll } from '../tasks/wake.js';
import type { ToolJob } from '../tasks/tools.js';
import { chooseNextStage, returnStage, startStage } from './pipeline-steps.js';

const say = (text: string, isError = false) => ({ content: [{ type: 'text' as const, text }], ...(isError ? { isError } : {}) });

/* A refusal the agent can act on is its answer; anything else is Hornhoof's fault. */
async function told(fn: () => Promise<string>) {
  try {
    return say(await fn());
  } catch (err) {
    if (err instanceof ApiError) return say(err.message, true);
    throw err;
  }
}

/* The tools of a division's pipeline (#2470). The manager starts a division's task on its pipeline with start_stage. A stage
   sends its work back with return_stage, to the stage its return link leads to: a stage's task goes to its department's
   head, so heads have it, and the division's manager. At a fork the manager chooses the way on with next_stage, and Hornhoof
   hands the work over (#2484). */
export function registerDivisionTools(server: McpServer, ctx: Ctx, job: ToolJob): void {
  if (job.agentKind !== 'head' && job.agentKind !== 'manager') return;
  const actor = { agentId: job.agentId };
  const found = async (ref: string | number) => {
    const task = await taskByRef(ctx, job.companyId, ref);
    if (!task) throw new ApiError(404, 'not_found', `There is no task ${ref}.`);
    return task;
  };
  server.registerTool(
    'return_stage',
    {
      description:
        "Sends a task of a division's pipeline stage back to the stage its return link leads to, with why: that stage's department gets a task with your reason, " +
        'and this task waits for it and goes on once it is accepted. to: the stage, by name, where there is more than one way back.',
      inputSchema: { task: TaskReference, reason: z.string().trim().min(1).max(1000), to: z.string().trim().min(1).max(60).optional() },
    },
    async ({ task: ref, reason, to }) => told(async () => {
      const task = await found(ref);
      const sent = await returnStage(ctx, actor, task.id, reason, to);
      await wakeAll(ctx, sent.wakes);
      return `#${task.number} went back to its earlier stage as #${sent.returned.number}. It waits for that and goes on once it is accepted; you are woken then.`;
    }),
  );
  if (job.agentKind !== 'manager') return;
  server.registerTool(
    'next_stage',
    {
      description:
        "At a fork of your division's pipeline, chooses where an accepted stage's work goes on: Hornhoof gives that stage's department its task, with the result, " +
        'held by its head, who alone is woken. task: the accepted stage task; to: the next stage, by name.',
      inputSchema: { task: TaskReference, to: z.string().trim().min(1).max(60) },
    },
    async ({ task: ref, to }) => told(async () => {
      const task = await found(ref);
      const went = await chooseNextStage(ctx, actor, task.id, to);
      await wakeAll(ctx, went.wakes);
      return `#${task.number} went on to ${to} as #${went.given.number}, with its head.`;
    }),
  );
  server.registerTool(
    'start_stage',
    {
      description:
        "Starts your division's task on its pipeline: the first stage's department gets its task under yours, held by its head, who alone is woken, and Hornhoof " +
        'hands the work on from stage to stage as each is accepted. task: your division\'s task; pipeline: by name, the default one when left out; stage: by name, ' +
        'the one the pipeline starts at when left out; title and brief: what that stage is to do.',
      inputSchema: {
        task: TaskReference,
        pipeline: z.string().trim().min(1).max(60).optional(),
        stage: z.string().trim().min(1).max(60).optional(),
        title: z.string().trim().min(1).max(120),
        brief: z.string().trim().min(1).max(600),
      },
    },
    async ({ task: ref, pipeline, stage, title, brief }) => told(async () => {
      const task = await found(ref);
      const started = await startStage(ctx, actor, task.id, { pipeline, stage, title, brief });
      await wakeAll(ctx, started.wakes);
      return `#${task.number} started at ${started.stage} as #${started.given.number}, with its department's head. Hornhoof hands it on as each stage is accepted.`;
    }),
  );
}
