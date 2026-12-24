import { useEffect, useState } from "react";
import type { Connection, CrewPanelProps, TokenPeriods, TokenSum } from "@contract";
import { useLocale } from "#locale";
import { useCrewCopy } from "./crewCopy";
import styles from "./crew.module.css";

/** The sum of what is told; `null` where nothing is. */
const sum = (...values: (number | null)[]) =>
  values.reduce((total, value) => (value === null ? total : (total ?? 0) + value), null);

/** A period is one short number over its parts as shares of a bar; the exact figures show under the tiles
    for the one hovered, focused or tapped, and are always there for reading aids. */
export function TokenReport({ tokens }: { tokens: TokenPeriods }) {
  const words = useCrewCopy();
  const { language } = useLocale();
  const exact = new Intl.NumberFormat(language);
  const short = new Intl.NumberFormat(language, { notation: "compact", maximumFractionDigits: 1 });
  const spent = tokens.available && !!sum(tokens.all.input, tokens.all.output, tokens.all.cacheRead, tokens.all.cacheWrite);
  const names = [words.tokensIn, words.tokensOut, words.tokensCache];
  const tile = (label: string, { input, output, cacheRead, cacheWrite }: TokenSum) => {
    const parts = [input, output, sum(cacheRead, cacheWrite)];
    return (
      <div key={label} tabIndex={0}>
        <dt>{label}</dt>
        <dd>
          <b>{short.format(sum(...parts) ?? 0)}</b>
          <span className={styles.tokenBar} aria-hidden>
            {parts.map((value, part) => !!value && <i key={part} data-part={part} style={{ flexGrow: value }} />)}
          </span>
          <span className={styles.tokenExact}>
            {parts.flatMap((value, part) => (value === null ? [] : [names[part] + "\u00a0" + exact.format(value)])).join(" · ")}
          </span>
        </dd>
      </div>
    );
  };
  return (
    <div className={styles.tokens}>
      <div className={styles.tokensHead}>
        <h4>{words.tokens}</h4>
        {spent && (
          <span aria-hidden>
            {names.map((name, part) => (
              <span key={part}>
                <i data-part={part} />
                {name}
              </span>
            ))}
          </span>
        )}
      </div>
      {spent ? (
        <dl>
          {tile(words.today, tokens.today)}
          {tile(words.week, tokens.week)}
          {tile(words.month, tokens.month)}
          {tile(words.allTime, tokens.all)}
        </dl>
      ) : (
        <p>{words.tokensNone}</p>
      )}
    </div>
  );
}

/** What one subscription spent on all its computers together (F100). */
export function together(reports: TokenPeriods[]): TokenPeriods {
  const add = (a: TokenSum, b: TokenSum): TokenSum => ({
    input: sum(a.input, b.input),
    output: sum(a.output, b.output),
    cacheRead: sum(a.cacheRead, b.cacheRead),
    cacheWrite: sum(a.cacheWrite, b.cacheWrite),
  });
  return reports.reduce(
    (a, b) =>
      !a.available ? b
      : !b.available ? a
      : { available: true, today: add(a.today, b.today), week: add(a.week, b.week), month: add(a.month, b.month), all: add(a.all, b.all) },
    { available: false },
  );
}

/** Read once when the card opens, from every computer of the subscription. There is no block until all have answered:
 * a sum without one of them would pass for the whole. */
export function Tokens({ accounts, load }: { accounts: Connection[]; load: NonNullable<CrewPanelProps["loadTokens"]> }) {
  const [tokens, set] = useState<TokenPeriods>();
  useEffect(() => {
    const controller = new AbortController();
    set(undefined);
    Promise.all(accounts.map((account) => load(account, controller.signal))).then(
      (reports) => !controller.signal.aborted && reports.every((r) => !!r) && set(together(reports)),
      () => {},
    );
    return () => controller.abort();
  }, [accounts.map((a) => [a.id, a.profileId, a.machineId].join(" ")).join("\n"), load]);
  return tokens ? <TokenReport tokens={tokens} /> : null;
}
