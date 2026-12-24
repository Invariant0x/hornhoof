// One card for each phone, in one of two groups: connected to the project, or near and not connected. Every member
// can use the buttons of a shared phone.
import { Eye, PlugZap, Smartphone } from "lucide-react";
import { Button, Notice, dashedFrame } from "#controls";
import { useCopy } from "#locale";
import type { Offered, Registered } from "./client";
import type { Shelved } from "./book";
import { copy } from "./copy";
import s from "./phones.module.css";

export type ShelfProps = Shelved & {
  off: boolean;
  /** The phone whose screen is being opened. */
  opening: string;
  onOpen: (phone: Registered) => void;
  /** Opens the window of connecting, for a phone that is seen and not paired. */
  onPair: () => void;
};

function Connected({ phone, ...shelf }: ShelfProps & { phone: Registered }) {
  const t = useCopy(copy);
  return (
    <article className={s.card} data-connected>
      <div className={s.icon}>
        <Smartphone />
      </div>
      <div className={s.bio}>
        <strong>{phone.name}</strong>
        <span data-ready={phone.online}>{phone.online ? t.online : t.notOnline}</span>
        {phone.holder && <small>{t.holder.replace("{name}", phone.holder)}</small>}
        <Notice error>{shelf.failed?.id === phone.id && t[shelf.failed.problem]}</Notice>
      </div>
      <div className={s.cardActions}>
        {phone.screen && (
          <Button variant="primary" disabled={shelf.off || !!shelf.opening} onClick={() => shelf.onOpen(phone)}>
            <Eye />
            {shelf.opening === phone.id ? t.checking : t.show}
          </Button>
        )}
        {!phone.online && (
          <Button disabled={shelf.off} onClick={shelf.onPair}>
            {t.connect}
          </Button>
        )}
        <Button disabled={shelf.off || shelf.busy !== ""} onClick={() => shelf.onLend(phone.id, false)}>
          <PlugZap />
          {t.disconnect}
        </Button>
      </div>
    </article>
  );
}

type NearProps = ShelfProps & {
  id: string;
  name: string;
  /** What the person is told under the name: an address, or what to do on the phone. */
  note?: string;
  onConnect?: () => void;
};

function Near({ id, name, note, onConnect, ...shelf }: NearProps) {
  const t = useCopy(copy);
  return (
    <article className={s.card + " " + s.near}>
      <div className={s.bio}>
        <strong>{name}</strong>
        {note && <small>{note}</small>}
        <Notice error>{shelf.failed?.id === id && t[shelf.failed.problem]}</Notice>
      </div>
      {onConnect && (
        <Button disabled={shelf.off || shelf.busy !== ""} onClick={onConnect}>
          {t.connect}
        </Button>
      )}
    </article>
  );
}

/** A phone the project does not have: what stands under its name and what its button does, by how far it is. */
function Found({ found, ...shelf }: ShelfProps & { found: Offered }) {
  const t = useCopy(copy);
  const name = found.model || t.unnamed;
  if (found.state === "unauthorized")
    return <Near {...shelf} id={found.ref} name={name} note={t.allow} />;
  if (found.state === "unpaired") {
    const several = shelf.nearby.filter((other) => other.state === "unpaired").length > 1;
    return <Near {...shelf} id={found.ref} name={name} note={several ? found.address : ""} onConnect={shelf.onPair} />;
  }
  return <Near {...shelf} id={found.ref} name={name} onConnect={() => shelf.onAdd(found)} />;
}

export function Shelf(props: ShelfProps) {
  const t = useCopy(copy);
  const connected = props.phones.filter((phone) => phone.lending);
  const stopped = props.phones.filter((phone) => !phone.lending);
  return (
    <>
      {connected.length > 0 && (
        <>
          <h4 className={s.group}>{t.connectedGroup}</h4>
          <div className={s.devices}>
            {connected.map((phone) => (
              <Connected key={phone.id} {...props} phone={phone} />
            ))}
          </div>
        </>
      )}
      <h4 className={s.group}>{t.nearGroup}</h4>
      <div className={s.pool + " " + dashedFrame}>
        {stopped.map((phone) => (
          <Near
            key={phone.id}
            {...props}
            id={phone.id}
            name={phone.name}
            onConnect={() => props.onLend(phone.id, true)}
          />
        ))}
        {props.nearby.map((found) => (
          <Found key={found.ref} {...props} found={found} />
        ))}
        {stopped.length + props.nearby.length === 0 && <p>{t.poolEmpty}</p>}
      </div>
    </>
  );
}
