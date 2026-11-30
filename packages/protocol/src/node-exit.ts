import { z } from 'zod';

export const NODE_LOG_BYTES = 16384;
export const NODE_LOG_LINES = 80;
export const NodeLog = z.string().max(NODE_LOG_BYTES)
  .refine(text => new TextEncoder().encode(text).byteLength <= NODE_LOG_BYTES, 'The node log is too large.')
  .refine(text => text.split('\n').length <= NODE_LOG_LINES, 'The node log has too many lines.');

/* The logs a node keeps of its own containers an update replaced (#2298): how many at most, and how much of one goes in one
   answer. index 1 is the newest; before: a byte where the part asked for ends, for the part before the one last given. */
export const KEPT_LOGS = 3;
export const KEPT_PART_BYTES = 24_000;
export const KeptLogAsk = z.object({ index: z.number().int().min(1).max(KEPT_LOGS), before: z.number().int().min(0).optional() });
export type KeptLogAsk = z.infer<typeof KeptLogAsk>;
/* What the node keeps, how many, and the part asked for of the one asked for, or null when it keeps no such log. */
export const KeptLogPart = z.object({ at: z.iso.datetime(), container: z.string().min(1).max(160), size: z.number().int().min(0), from: z.number().int().min(0), text: z.string().max(KEPT_PART_BYTES) });
export const KeptLogs = z.object({ count: z.number().int().min(0).max(KEPT_LOGS), log: KeptLogPart.nullable() });
export type KeptLogs = z.infer<typeof KeptLogs>;

export const NodeStopReason = z.enum(['hornhoof_update', 'node_update', 'program_update', 'stopped', 'server_restart']);
export type NodeStopReason = z.infer<typeof NodeStopReason>;
const ended = { startedAt: z.iso.datetime().nullable(), at: z.iso.datetime().nullable(), log: NodeLog };

/* A missing clean-stop marker proves an unclean exit, not the signal or memory condition that caused it. */
export const NodeExit = z.discriminatedUnion('kind', [
  z.object({ ...ended, kind: z.literal('planned'), reason: NodeStopReason }),
  z.object({ ...ended, kind: z.literal('unplanned'), reason: z.enum(['unclean_exit', 'killed', 'out_of_memory', 'disconnected']) }),
  z.object({ ...ended, kind: z.literal('unknown'), reason: z.literal('unknown') }),
]);
export type NodeExit = z.infer<typeof NodeExit>;
