import { useEffect, useState, type ComponentType, type SVGProps } from "react";
import { client, type Overview } from "./client";
import { Logo } from "./logo";
import { words, useSlackText } from "./copy";

export const ENDPOINT = "/api/shared/slack";

/** What the messenger draws for a service of communication: a button with the mark, the name and a state. */
export type Connector = Readonly<{
  id: "slack";
  label: string;
  Logo: ComponentType<SVGProps<SVGSVGElement>>;
  state: "ready" | "linked" | "error" | "setup";
  open: () => void;
}>;

/**
 * The connector of the service for the one who looks, from the answer of `GET /`. A working integration (an app
 * is connected, the owner allowed sending, Slack answers) shows its state. Before that only the owner, whose
 * answer has `admin`, gets a button to begin the setup; anyone else gets nothing.
 */
export function connectorFor(
  overview: Overview | undefined,
  open: () => void,
  label: string = words.en.connector,
  setupLabel: string = words.en.connectorSetup,
): Connector | undefined {
  if (!overview) return undefined;
  const base: Omit<Connector, "state"> = { id: "slack", label, Logo, open };
  const working = overview.app && overview.ready && overview.sending;
  if (!working || (overview.status !== "slack_unreachable" && overview.status !== "running")) {
    return overview.admin ? { ...base, label: setupLabel, state: "setup" } : undefined;
  }
  if (overview.status === "slack_unreachable") return { ...base, state: "error" };
  return { ...base, state: overview.link.state === "linked" ? "linked" : "ready" };
}

const REFRESH_MS = 30_000;

/** For the host: reads `GET /` itself and gives the connector, or nothing while the integration does not work. */
export function useConnector({ paused = false, open }: { paused?: boolean; open: () => void }): Connector | undefined {
  const [overview, setOverview] = useState<Overview>();
  const text = useSlackText();
  useEffect(() => {
    let alive = true;
    const read = () =>
      client(ENDPOINT)
        .overview()
        .then((v) => alive && setOverview(v))
        .catch(() => alive && setOverview(undefined));
    read();
    const timer = setInterval(read, REFRESH_MS);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [paused]);
  return connectorFor(overview, open, text.connector, text.connectorSetup);
}
