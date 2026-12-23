// Every member can use the controls for a shared phone.
import { useContext, useState } from "react";
import { Smartphone } from "lucide-react";
import { Button, Notice } from "#controls";
import { useCopy } from "#locale";
import { appsText, type Registered } from "./client";
import { Book, type Again, type Said } from "./book";
import { copy } from "./copy";
import s from "./phones.module.css";

export type ShelfProps = {
  phones: Registered[];
  busy: string;
  notice?: Said;
  paused: boolean;
  onLend: (id: string, lending: boolean) => void;
  onSave: (id: string, text: string) => void;
  again?: Again;
  onAgain?: (again: Again) => void;
};

type MineProps = { phone: Registered; off: boolean } & Pick<
  ShelfProps,
  "notice" | "again" | "onAgain" | "onLend" | "onSave"
>;

/** A phone of this computer the server no longer knows by any of its list, as after a restart. */
function Lost({ phone, off, again, onAgain }: Omit<MineProps, "notice" | "onLend" | "onSave">) {
  const t = useCopy(copy);
  if (phone.problem !== "unrecognized") return null;
  return (
    <>
      <small>{t.lost}</small>
      {again?.phone.id === phone.id && (
        <Button disabled={off} onClick={() => onAgain?.(again)}>
          {t.addAgain}
        </Button>
      )}
    </>
  );
}

function Mine({ phone, off, notice, again, onAgain, onLend, onSave }: MineProps) {
  const t = useCopy(copy);
  const [text, setText] = useState(appsText(phone.apps ?? []));
  const lending = phone.lending;
  const shown = notice?.id === phone.id ? notice : undefined;
  return (
    <div className={s.mine}>
      <Lost phone={phone} off={off} again={again} onAgain={onAgain} />
      <Button variant={lending ? "danger" : "primary"} disabled={off} onClick={() => onLend(phone.id, !lending)}>
        {lending ? t.lendStop : t.lendResume}
      </Button>
      {!lending && <small>{t.stopped}</small>}
      <details className={s.apps}>
        <summary>{t.appsTitle}</summary>
        <textarea
          aria-label={t.appsTitle}
          rows={4}
          spellCheck={false}
          value={text}
          onChange={(e) => setText(e.target.value)}
        />
        <small>{t.appsHint}</small>
        <Button disabled={off} onClick={() => onSave(phone.id, text)}>
          {t.appsSave}
        </Button>
      </details>
      <Notice error={shown?.error}>{shown?.text}</Notice>
    </div>
  );
}

/** The project's phones as they are shown, with nothing fetched. */
export function Shelf(props: ShelfProps) {
  const t = useCopy(copy);
  const off = props.paused || props.busy !== "";
  return (
    <div className={s.phones + " " + s.registry}>
      <small>{t.frameNotice}</small>
      {props.phones.length > 0 && <h4>{t.others}</h4>}
      <div className={s.devices}>
        {props.phones.map((phone) => (
          <article key={phone.id} className={s.card}>
            <div className={s.icon}>
              <Smartphone />
            </div>
            <div className={s.bio}>
              <strong>{phone.name}</strong>
              <small>{phone.owner.name}</small>
              {phone.problem === "not_listed" && <small>{t.notListed}</small>}
              <Mine
                phone={phone}
                off={off}
                notice={props.notice}
                again={props.again}
                onAgain={props.onAgain}
                onLend={props.onLend}
                onSave={props.onSave}
              />
            </div>
          </article>
        ))}
      </div>
    </div>
  );
}

/** The registry of the project: the lists `Project` has read, shown in `Shelf`. */
export function Registry({ paused = false }: { paused?: boolean }) {
  return <Shelf {...useContext(Book)} paused={paused} />;
}
