import type { Connector } from "#controls";
import { useCopy } from "#locale";
import { workChatCopy } from "./workChatCopy";
import s from "./connectors.module.css";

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
