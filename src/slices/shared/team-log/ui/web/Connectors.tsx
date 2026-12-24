import type { ComponentType, SVGProps } from "react";
import { useCopy } from "#locale";
import { workChatCopy, type ServiceState } from "./workChatCopy";
import s from "./connectors.module.css";

/** A messaging service for this viewer (handoff COMMUNICATIONS §1). Its slice gives the mark, the localized
    label and the state, and opens its own panel; `setup` (not connected yet) comes only to the local owner,
    anyone else gets no connector until the service works. */
export type Connector = Readonly<{
  id: "telegram" | "slack";
  label: string;
  Logo: ComponentType<SVGProps<SVGSVGElement>>;
  state: ServiceState;
  open: () => void;
}>;

/** The short visible name: the id with a capital first letter. */
const shortName = (id: string) => id.charAt(0).toUpperCase() + id.slice(1);

/** The services' own buttons above the conversations: the service's mark and its short name. The action or
    the state is in the label and the title. Without a connector there is no button. */
export function Connectors({ list }: { list?: readonly Connector[] }) {
  const t = useCopy(workChatCopy);
  if (!list?.length) return null;
  return (
    <nav className={s.services} aria-label={t.services}>
      {list.map(({ id, label, Logo, state, open }) => {
        const name = state === "setup" ? label : label + " · " + t.serviceState(state);
        return (
          <button key={id} type="button" className={s.service} data-service={id} data-state={state} aria-label={name} title={name} onClick={open}>
            <Logo aria-hidden focusable="false" />
            <span>{shortName(id)}</span>
          </button>
        );
      })}
    </nav>
  );
}
