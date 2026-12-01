import { encryptSecret, decryptSecret } from '../../crypto/secrets.js';
import type { companyMcpServers } from '../../db/schema.js';
import { ToolProblem } from './connection.js';

type Grant = Omit<typeof companyMcpServers.$inferSelect, 'id' | 'grantEnc'>;
const scope = (g: Grant) =>
  JSON.stringify([
    'company-mcp',
    g.companyId,
    g.name,
    g.revision,
    g.url,
    [...g.agentIds].sort(),
    Object.entries(g.operations).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)),
  ]);

/* A database edit cannot redirect a saved credential or silently change the
   operation modes and recipients the signed-in owner authorized. */
export function sealGrant(grant: Grant, bearer: string | null, key: Buffer) {
  return encryptSecret(JSON.stringify({ scope: scope(grant), bearer }), key);
}

export function openGrant(row: Grant & { grantEnc: string }, key: Buffer): string | null {
  try {
    const saved = JSON.parse(decryptSecret(row.grantEnc, key));
    if (saved.scope === scope(row) && (saved.bearer === null || typeof saved.bearer === 'string')) return saved.bearer;
  } catch {
    /* Invalid or obsolete settings cannot authorize a request. */
  }
  throw new ToolProblem('source_denied');
}
