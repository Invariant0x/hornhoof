import { useEffect, useState, type ComponentType, type SVGProps } from "react";
import { client, type Overview } from "./client";
import { useTelegramText, words } from "./copy";
import { Logo } from "./logo";
import { ENDPOINT } from "./view";

/** What the messenger draws for a service of communication: a button with the mark, the name and a state. */
export type Connector = Readonly<{
  id: "telegram";
  label: string;
  Logo: ComponentType<SVGProps<SVGSVGElement>>;
  /** `setup`: the bot does not work yet and only the owner sees it, to open the setup. */
  state: "ready" | "linked" | "error" | "setup";
  open: () => void;
}>;

/** Faults of the bot that the viewer can only wait out: the connector stays and shows them. */
const FAULTS: ReadonlySet<string> = new Set(["telegram_unreachable", "bot_taken"]);

function stateOf(overview: Overview): Connector["state"] | undefined {
  const works = overview.ready && !!overview.bot;
  if (works && FAULTS.has(overview.status)) return "error";
  if (works && overview.status === "running") return overview.link.state === "linked" ? "linked" : "ready";
  // The local owner (the overview carries the owner's part only for them) can always begin the setup here.
  return overview.admin ? "setup" : undefined;
}

/**
 * The connector of the service for the one who looks, from the answer of `GET /`. For everyone but the owner
 * there is none until the integration works: the server runs the slice, a bot is connected with a stored token,
 * and Telegram answers. The owner has it always: `setup` until then, so the setup can start from the messenger.
 */
export function connectorFor(
  overview: Overview | undefined,
  open: () => void,
  label: string = words.en.title,
  setupLabel: string = words.en.connectSetup,
): Connector | undefined {
  if (!overview) return undefined;
  const state = stateOf(overview);
  return state && { id: "telegram", label: state === "setup" ? setupLabel : label, Logo, state, open };
}

/** Reads `GET /` once; a viewer the server refuses (signed out, outside address, no rights) gets nothing. */
export async function readOverview(endpoint: string): Promise<Overview | undefined> {
  try {
    return await client(endpoint).overview();
  } catch {
    return undefined;
  }
}

/** The connector from one reading of `GET /`. */
export async function readConnector(
  endpoint: string,
  open: () => void,
  label: string = words.en.title,
  setupLabel: string = words.en.connectSetup,
): Promise<Connector | undefined> {
  return connectorFor(await readOverview(endpoint), open, label, setupLabel);
}

const REFRESH_MS = 30_000;

/** For the host: reads `GET /` itself and gives the connector, or nothing while the integration does not work. */
export function useConnector({ paused = false, open }: { paused?: boolean; open: () => void }): Connector | undefined {
  const [overview, setOverview] = useState<Overview>();
  const t = useTelegramText();
  useEffect(() => {
    let alive = true;
    const read = () =>
      readOverview(ENDPOINT).then((next) => {
        if (alive) setOverview(next);
      });
    void read();
    const timer = window.setInterval(read, REFRESH_MS);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [paused]);
  return connectorFor(overview, open, t.title, t.connectSetup);
}
