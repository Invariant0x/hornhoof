import { useMessengerOverview, type Connector } from "#controls";
import { client, type Overview } from "./client";
import { useTelegramText, words } from "./copy";
import { Logo } from "./logo";
import { ENDPOINT } from "./view";

/** Faults of the bot that the viewer can only wait out: the connector stays and shows them. */
const FAULTS: ReadonlySet<string> = new Set(["telegram_unreachable", "bot_taken"]);

function stateOf(overview: Overview): Connector["state"] | undefined {
  const works = overview.ready && !!overview.bot;
  if (works && FAULTS.has(overview.status)) return "error";
  if (works && overview.status === "running") return overview.linked ? "linked" : "ready";
  // The captain (the overview carries the owner's part only for them) can always begin the setup here.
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
  copy: { title: string; connectSetup: string } = words.en,
): Connector | undefined {
  if (!overview) return undefined;
  const state = stateOf(overview);
  return state && { id: "telegram", label: state === "setup" ? copy.connectSetup : copy.title, Logo, state, open };
}

const readOverview = (signal: AbortSignal) => client(ENDPOINT).overview(signal);

/** For the host: reads `GET /` itself and gives the connector, or nothing while the integration does not work. */
export function useConnector({ paused = false, open }: { paused?: boolean; open: () => void }): Connector | undefined {
  const overview = useMessengerOverview(readOverview, paused);
  return connectorFor(overview, open, useTelegramText());
}
