import { eq } from 'drizzle-orm';
import type { FastifyInstance } from 'fastify';
import { z } from 'zod';
import type { Ctx } from '../../app.js';
import { requireDepartmentChanger } from '../../auth/departments.js';
import { requirePerson, type Person } from '../../auth/session.js';
import { encryptSecret } from '../../crypto/secrets.js';
import type { Db } from '../../db/client.js';
import { googleSheets } from '../../db/schema.js';
import { ApiError } from '../../errors.js';
import { checkShareEmail, parseGoogleCredentials } from './sheets.js';

type Row = typeof googleSheets.$inferSelect;
type PutPayload = z.infer<typeof PutBody>;

const PutBody = z
  .object({
    credentials: z.string().max(32_000).optional(),
    shareEmail: z.string().max(254).nullable().optional(),
  })
  .strict();

export const googleSheetsView = (row: Row) => ({
  kind: row.kind,
  account: row.account,
  shareEmail: row.shareEmail,
  keyLast4: row.keyLast4,
});

async function checkWholeCompanyPerson(db: Db, me: Person): Promise<void> {
  if (me.via) throw new ApiError(403, 'forbidden', 'A person connects Google Sheets directly in Company settings.');
  await requireDepartmentChanger(db, me, null);
}

function resolveShareEmail(body: PutPayload, saved: Row | undefined): string | null {
  return body.shareEmail === undefined ? (saved?.shareEmail ?? null) : checkShareEmail(body.shareEmail);
}

async function saveShareEmailOnly(db: Db, savedId: string, shareEmail: string | null, personId: string): Promise<Row> {
  const [updated] = await db
    .update(googleSheets)
    .set({ shareEmail, updatedBy: personId, updatedAt: new Date() })
    .where(eq(googleSheets.id, savedId))
    .returning();
  return updated!;
}

async function saveCredentialsRow(
  ctx: Ctx,
  me: Person,
  saved: Row | undefined,
  rawCreds: string,
  shareEmail: string | null,
): Promise<Row> {
  const parsed = parseGoogleCredentials(rawCreds);
  const values = {
    kind: parsed.secret.kind,
    account: parsed.account,
    shareEmail,
    credentialsEnc: encryptSecret(JSON.stringify(parsed.secret), ctx.config.secret),
    keyLast4: parsed.keyLast4,
    updatedBy: me.id,
    updatedAt: new Date(),
  };
  const [row] = saved
    ? await ctx.db.update(googleSheets).set(values).where(eq(googleSheets.id, saved.id)).returning()
    : await ctx.db.insert(googleSheets).values({ companyId: me.companyId, ...values }).returning();
  return row!;
}

async function upsertGoogleSheets(ctx: Ctx, me: Person, body: PutPayload): Promise<Row> {
  const [saved] = await ctx.db.select().from(googleSheets).where(eq(googleSheets.companyId, me.companyId));
  const rawCreds = body.credentials?.trim() ?? '';
  if (!rawCreds && !saved) {
    throw new ApiError(400, 'validation', 'Paste the Google JSON key to connect Google Sheets.', 'google_sheets_invalid');
  }
  const shareEmail = resolveShareEmail(body, saved);
  return rawCreds
    ? saveCredentialsRow(ctx, me, saved, rawCreds, shareEmail)
    : saveShareEmailOnly(ctx.db, saved!.id, shareEmail, me.id);
}

export function googleSheetsRoutes(app: FastifyInstance, ctx: Ctx): void {
  const { db } = ctx;

  app.get('/api/google-sheets', async req => {
    const me = await requirePerson(req, db);
    await checkWholeCompanyPerson(db, me);
    const [row] = await db.select().from(googleSheets).where(eq(googleSheets.companyId, me.companyId));
    return { google: row ? googleSheetsView(row) : null };
  });

  app.put('/api/google-sheets', async req => {
    const me = await requirePerson(req, db);
    await checkWholeCompanyPerson(db, me);
    const row = await upsertGoogleSheets(ctx, me, PutBody.parse(req.body));
    ctx.bus.publish(me.companyId, { type: 'org' });
    return { google: googleSheetsView(row) };
  });

  app.delete('/api/google-sheets', async (req, reply) => {
    const me = await requirePerson(req, db);
    await checkWholeCompanyPerson(db, me);
    await db.delete(googleSheets).where(eq(googleSheets.companyId, me.companyId));
    ctx.bus.publish(me.companyId, { type: 'org' });
    return reply.code(204).send();
  });
}
