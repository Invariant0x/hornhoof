import { useEffect, useState } from "react";
import type { Connection, CrewPanelProps, Directory, TokenPeriods, TokenSum } from "@contract";
import { useLocale } from "#locale";
import { useCrewCopy } from "./crewCopy";
import styles from "./crew.module.css";

/** The sum of what is told; `null` where nothing is. */
const sum = (...values: (number | null)[]) =>
  values.reduce((total, value) => (value === null ? total : (total ?? 0) + value), null);

/** A period is one short number over its parts as shares of a bar; the exact figures show under the tiles
    for the one hovered, focused or tapped, and are always there for reading aids. */
export function TokenReport({ tokens, without = [] }: { tokens: TokenPeriods; without?: string[] }) {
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
      {without.length > 0 && <p>{words.tokensWithout(without.join(", "))}</p>}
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

type Load = NonNullable<CrewPanelProps["loadTokens"]>;

/** The sum of the computers that answered and the records of those that told no sums; nothing when none answered. */
export async function readTogether(accounts: Connection[], load: Load, signal: AbortSignal) {
  const reports = await Promise.all(accounts.map((account) => load(account, signal).catch(() => undefined)));
  const missing = accounts.filter((_, i) => {
    const report = reports[i];
    return !report || (!report.available && report.unread);
  });
  if (reports.some(Boolean)) return { tokens: together(reports.flatMap((r) => r ?? [])), missing };
}

/** Read once when the card opens, from every computer of the subscription; a sum that lacks one of them says whose. */
export function Tokens({ accounts, machines, load }: { accounts: Connection[]; machines: Directory["machines"]; load: Load }) {
  const [read, set] = useState<Awaited<ReturnType<typeof readTogether>>>();
  useEffect(() => {
    const controller = new AbortController();
    set(undefined);
    void readTogether(accounts, load, controller.signal).then((all) => !controller.signal.aborted && set(all));
    return () => controller.abort();
  }, [accounts.map((a) => [a.id, a.profileId, a.machineId].join(" ")).join("\n"), load]);
  if (!read) return null;
  const names = read.missing.map((a) => machines.find((m) => m.id === a.machineId)?.name ?? a.machineId!);
  return <TokenReport tokens={read.tokens} without={names} />;
}
