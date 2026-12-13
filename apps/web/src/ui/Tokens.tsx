import { useEffect, useState, type Dispatch, type ReactNode, type SetStateAction } from 'react';
import { api } from '../api';
import { useLanguage, useT, type Language, type Messages } from '../i18n';
import type { ModelTokens, SubView, TokenPeriods, TokenSum } from '../types';
import { Block, Blocks, Meter, Rows, type Row } from './CardBlocks';
import { LoadState, noneYet, useLoad, type LoadPart } from './Loading';
import { tokenCount } from './token-count';
import { keepUnits, NBSP } from './units';

const PERIODS = ['today', 'week', 'month', 'all'] as const;

type Tokens = { tokens: TokenPeriods; models: ModelTokens[] };
/* A server that keeps no tokens for the plan: an answer, with nothing to show. */
const NONE = 'none';

const viewerZone = () => Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';

type Own = Tokens | typeof NONE | null;

/* Asks for a subscription's tokens and keeps the answer, or why it failed, while the card still wants it: a server that keeps
   none for the plan answers that it has none. Returns what stops the card wanting the answer. */
function askTokens(id: string, setOwn: Dispatch<SetStateAction<Own>>, setFailure: (failure: unknown) => void): () => void {
  let live = true;
  setFailure(null);
  api.get<{ tokens: TokenPeriods; models?: ModelTokens[] }>(`/api/subscriptions/${id}/tokens?zone=${encodeURIComponent(viewerZone())}`).then(
    answer => live && setOwn({ tokens: answer.tokens, models: answer.models ?? [] }),
    error => live && (noneYet(error) ? setOwn(o => o ?? NONE) : setFailure(error)),
  );
  return () => {
    live = false;
  };
}

/* What the card shows: its own answer, else the list's sums, else that there are none, or nothing yet. */
function tokensShown(own: Own, sums: TokenPeriods | undefined): Own {
  const fromList = sums ? { tokens: sums, models: [] } : null;
  return own === NONE ? (fromList ?? NONE) : (own ?? fromList);
}

/* What a subscription's turns used, its today from midnight where the viewer is, and its 30 days by model, as a part of
   the card's load. The list's sums, whose day is UTC's, stand in until the card's own answer comes, and again when a new
   turn adds to them. An older server tells no models. */
function useTokens(sub: SubView): LoadPart & { data: Own } {
  const [own, setOwn] = useState<Own>(null);
  const [failure, setFailure] = useState<unknown>(null);
  const [round, setRound] = useState(0);
  const turns = sub.tokens?.all.turns;
  useEffect(() => askTokens(sub.id, setOwn, setFailure), [sub.id, turns, round]);
  return { data: tokensShown(own, sub.tokens), failure, load: () => setRound(r => r + 1) };
}

/* A figure in one piece that reads left to right, its number with its unit or percent sign, so a page laid out right to
   left keeps «25 млн» whole and the words around it stand mirrored (Design #1053). */
const Piece = ({ text }: { text: string }) => <bdi dir="ltr">{text}</bdi>;

/* A count of tokens on screen, short from a million. */
export function TokenCount({ count }: { count: number }) {
  const { language } = useLanguage();
  return <Piece text={tokenCount(language, count)} />;
}

/* A period's row: its name in one piece as «7 дней», the short count with the whole one in its tooltip and for a screen
   reader, then input, output and cache, each on one line with its count. A period with no turns stands muted. */
function periodRow(t: Messages, language: Language, period: (typeof PERIODS)[number], sum: TokenSum): Row {
  const label = t.subs.tokens[period];
  const full = t.subs.tokens.full(new Intl.NumberFormat(language).format(sum.total), sum.total);
  const split = [[t.subs.tokens.input, sum.input], [t.subs.tokens.output, sum.output], [t.subs.tokens.cache, sum.cacheRead + sum.cacheWrite]] as const;
  return [period, <Piece text={keepUnits(label)} />, (
    <span className={sum.turns ? 'tk-sum' : 'tk-sum na'}>
      <b title={full}><span aria-hidden="true"><TokenCount count={sum.total} /></span><span className="sr">{full}</span></b>
      <span className="tk-split">{split.map(([term, count]) => <span key={term}>{`${term}${NBSP}`}<TokenCount count={count} /></span>)}</span>
    </span>
  )];
}

/* Each model's number over its share of the connection's 30 days, the largest first, under the name the connection lists
   it by. */
function ModelShares({ models, modelNames }: { models: ModelTokens[]; modelNames?: SubView['models'] }) {
  const t = useT();
  const { language } = useLanguage();
  const whole = models.reduce((sum, m) => sum + m.total, 0);
  if (!whole) return null;
  const share = new Intl.NumberFormat(language, { style: 'percent' });
  const name = (model: string | null) => (model === null ? t.subs.tokens.defaultModel : (modelNames?.find(m => m.id === model)?.name ?? model));
  return (
    <Block title={t.subs.tokens.byModel}>
      <Rows rows={models.map(m => [m.model ?? '', <bdi dir="auto">{name(m.model)}</bdi>, (
        <span className="cb-meter">
          <span className="tk-model"><Piece text={new Intl.NumberFormat(language).format(m.total)} /><small><Piece text={share.format(m.total / whole)} /></small></span>
          <Meter used={m.total / whole} />
        </span>
      )])} />
    </Block>
  );
}

/* The one block that stands for the tokens while they come, or where there are none. */
function TokenNote({ children }: { children: ReactNode }) {
  const t = useT();
  return <Blocks><Block wide title={t.subs.tokens.title}>{children}</Block></Blocks>;
}

/* Pure presentation of a period summary and model breakdown. */
export function TokenReport({ tokens, models, modelNames }: { tokens: TokenPeriods; models: ModelTokens[]; modelNames?: SubView['models'] }) {
  const t = useT();
  const { language } = useLanguage();
  return (
    <Blocks>
      <Block title={t.subs.tokens.title}>
        <Rows rows={PERIODS.map(period => periodRow(t, language, period, tokens[period]))} />
        {tokens.all.noData > 0 && <p className="cb-note">{t.subs.tokens.noData(tokens.all.noData)}</p>}
      </Block>
      <ModelShares models={models} modelNames={modelNames} />
    </Blocks>
  );
}

/* The Usage tab of a plan's card: the tokens of the subscription today, in 7 and 30 days and all along, each split into
   input, output and cache, with the turns whose program told none, and beside them the 30 days by model where turns told
   theirs. */
export function UsagePanel({ sub }: { sub: SubView }) {
  const t = useT();
  const part = useTokens(sub);
  const load = useLoad([part]);
  const own = part.data;
  /* Until the tokens came, their room holds the ring: it never says that there were no turns before the answer. */
  if (load.phase !== 'done') return <TokenNote><LoadState load={load} /></TokenNote>;
  if (!own || own === NONE) return <TokenNote><p className="cb-note cb-row">{t.subs.tokens.none}</p></TokenNote>;
  const { tokens, models } = own;
  return <TokenReport tokens={tokens} models={models} modelNames={sub.models} />;
}
