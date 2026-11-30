import { z } from 'zod';

/* What a machine's updater says of a service of its install: one it had to start again, one only an update starts, or
   one written down as stopped until a time. It writes services.json into the folder it shares with the keeper, the
   keeper passes it on with its report, and Operations hears of it. Only words the server knows are taken, never text of
   the machine's own, since they go into what an employee is asked. */

export const SERVICES_FILE = 'services.json';
const SERVICE_STATES = ['down', 'sick', 'looping', 'stale', 'unmade', 'held'] as const;

/* Seconds since 1970. */
const Seconds = z.number().int().min(0).max(9_999_999_999);

const ServiceTrouble = z.object({
  service: z.string().regex(/^[a-z][a-z0-9_-]{0,62}$/),
  /* When the trouble began. */
  since: Seconds,
  state: z.enum(SERVICE_STATES),
  /* The code it stopped with, for one that stopped. */
  exit: z.number().int().min(0).max(255).nullable(),
  restarts: z.number().int().min(0).max(1_000_000),
  gaveUp: Seconds.nullable(),
  recovered: Seconds.nullable(),
  /* Until when a service written down as stopped stays so. */
  until: Seconds.nullable(),
});
export type ServiceTrouble = z.infer<typeof ServiceTrouble>;

/* The latest twenty at most, as the updater writes them. */
export const ServiceTroubles = z.array(ServiceTrouble).max(20);
export const ServiceReport = z.object({ incidents: ServiceTroubles });
