import type { McpServer } from '@modelcontextprotocol/sdk/server/mcp.js';
import { z } from 'zod';
import type { Ctx } from '../../app.js';
import { ApiError } from '../../errors.js';
import { TaskReference } from '../tasks/external-wait.js';
import { taskByRef } from '../tasks/lookup.js';
import { wakeAll } from '../tasks/wake.js';
import type { ToolJob } from '../tasks/tools.js';
import { returnStage } from './handoff.js';

const say = (text: string, isError = false) => ({ content: [{ type: 'text' as const, text }], ...(isError ? { isError } : {}) });

/* The tool a stage of a division's pipeline sends its work back with, to the stage its return link leads to (#2470). A stage's
   task goes to its department's head, so heads have it, and the division's manager. */
export function registerDivisionTools(server: McpServer, ctx: Ctx, job: ToolJob): void {
  if (job.agentKind !== 'head' && job.agentKind !== 'manager') return;
  server.registerTool(
    'return_stage',
    {
      description:
        "Sends a task of a division's pipeline stage back to the stage its return link leads to, with why: that stage's department gets a task with your reason, " +
        'and this task waits for it and goes on once it is accepted. to: the stage, by name, where there is more than one way back.',
      inputSchema: { task: TaskReference, reason: z.string().trim().min(1).max(1000), to: z.string().trim().min(1).max(60).optional() },
    },
    async ({ task: ref, reason, to }) => {
      try {
        const task = await taskByRef(ctx, job.companyId, ref);
        if (!task) return say(`There is no task ${ref}.`, true);
        const sent = await returnStage(ctx, { agentId: job.agentId }, task.id, reason, to);
        await wakeAll(ctx, sent.wakes);
        return say(`#${task.number} went back to its earlier stage as #${sent.returned.number}. It waits for that and goes on once it is accepted; you are woken then.`);
      } catch (err) {
        if (err instanceof ApiError) return say(err.message, true);
        throw err;
      }
    },
  );
}
