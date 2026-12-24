import { ConnectPanel as SlackPanel, SlackLink, useConnector as useSlack } from "../../slices/shared/slack/ui/web";
import type { Connector } from "../../slices/shared/team-log/ui/web";
import { ConnectPanel as TelegramPanel, TelegramNick, useConnector as useTelegram } from "../../slices/shared/telegram/ui/web";
import type { Service } from "./address";

/** A person's own messenger accounts, for their settings: who writes from there is that person. */
export function MessengerLinks({ paused }: { paused: boolean }) {
  return (
    <>
      <h2>Telegram</h2>
      <TelegramNick paused={paused} />
      <h2>Slack</h2>
      <SlackLink paused={paused} />
    </>
  );
}

/** The service panel of the address (/chat/connect/<service>) and how to open or close one. */
export type ServiceRoute = { service?: Service; open: (service: Service | undefined) => void };

/**
 * Telegram and Slack in the Communications centre (COMMUNICATIONS §1–2): the buttons of the services that work for
 * this person, each opening its address, and the panel of the service the address opens. The panel is the slice's
 * own ConnectPanel: it decides what this person sees, and the owner sets the service up there.
 */
export function useServices(paused: boolean, connect: ServiceRoute) {
  const telegram = useTelegram({ paused, open: () => connect.open("telegram") });
  const slack = useSlack({ paused, open: () => connect.open("slack") });
  const connectors: Connector[] = [];
  if (telegram) connectors.push(telegram);
  if (slack) connectors.push(slack);
  const panel = connect.service === "telegram" ? <TelegramPanel paused={paused} />
    : connect.service === "slack" ? <SlackPanel paused={paused} /> : undefined;
  return { connectors, panel };
}
