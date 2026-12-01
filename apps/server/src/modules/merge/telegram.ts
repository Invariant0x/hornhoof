import type { Facts, Query } from './facts.js';
import type { MergeReader } from './snapshot.js';

/* The database from before a restore owns the part of each bot's queue already confirmed by its polling position.
   The restored database can hold older copies of those rows or newer input beyond that position. */
export async function recoverTelegram(q: Query, source: MergeReader, facts: Facts, companyId: string): Promise<void> {
  const offsets = new Map<string, number>();
  for await (const page of source.pagesOf(facts.tables.get('telegram_bots')!)) {
    const bots = page.map(({ id, agent_id, bot_user_id, update_offset }) => ({ id, agent_id, bot_user_id, update_offset }));
    const matched = await q<{ id: string; offset: string }>(
      `WITH moved AS (
         UPDATE public.telegram_bots b SET update_offset = GREATEST(b.update_offset, s.update_offset)
         FROM jsonb_to_recordset($1::jsonb) AS s(id uuid, agent_id uuid, bot_user_id bigint, update_offset bigint)
         WHERE b.id = s.id AND b.company_id = $2::uuid AND b.agent_id = s.agent_id AND b.bot_user_id = s.bot_user_id
         RETURNING b.id, s.update_offset
       ), discarded AS (
         DELETE FROM public.telegram_incoming i USING moved m WHERE i.bot_id = m.id AND i.update_id < m.update_offset
       )
       SELECT id, update_offset::text AS offset FROM moved`,
      [JSON.stringify(bots), companyId],
    );
    for (const { id, offset } of matched) offsets.set(id, Number(offset));
  }
  for await (const page of source.pagesOf(facts.tables.get('telegram_incoming')!)) {
    if (page.some(row => !offsets.has(String(row.bot_id)))) throw new Error('A kept Telegram queue has no matching bot in the restored database.');
    if (page.some(row => Number(row.update_id) >= offsets.get(String(row.bot_id))!)) throw new Error('A kept Telegram queue exceeds its polling position.');
    try {
      await q(
        `INSERT INTO public.telegram_incoming
         SELECT * FROM jsonb_populate_recordset(NULL::public.telegram_incoming, $1::jsonb)`,
        [JSON.stringify(page)],
      );
    } catch (error) {
      /* The SQL error may include the bound payload. Keep it out of the merge's error record. */
      throw new Error('Could not recover the kept Telegram queue.', { cause: error });
    }
  }
}
