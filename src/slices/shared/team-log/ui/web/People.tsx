import { useCopy } from "#locale";
import { Button, Portrait } from "#controls";
import { Check, Plus, Users } from "lucide-react";
import { copy } from "./copy";
import type { Runtime } from "./meeting";
import { localImage } from "./workChatState";
import s from "./meeting.module.css";

export function Avatar({ id, name, runtime }: { id: string; name: string; runtime: Runtime }) {
  const person = runtime.directory?.members.find((p) => p.id === id);
  const profile = runtime.profiles?.[id];
  const image = person?.photo ?? profile?.image;
  return (
    <Portrait name={name} image={localImage(image) ? image : undefined} position={person?.photo ? undefined : profile?.position}
      sheet={person?.avatar === undefined ? "300%" : "500%"} className={s.avatar} />
  );
}

type Props = {
  runtime: Runtime;
  ids: string[];
  locked: boolean;
  change: (ids: string[]) => void;
  done: () => void;
};
export function People({ runtime, ids, locked, change, done }: Props) {
  const t = useCopy(copy);
  const leads = runtime.roster.filter((p) => p.route && p.lead);
  const available = runtime.roster.filter((p) => p.route);
  return (
    <section className={s.invite} aria-label={t.choose}>
      <div className={s.row}>
        <Button
          disabled={locked || !available.length}
          onClick={() => change(available.map((p) => p.id))}
        >
          <Users />
          {t.all}
        </Button>
        <Button disabled={locked || !leads.length} onClick={() => change(leads.map((p) => p.id))}>
          {t.leads}
        </Button>
        {ids.length>0&&<Button variant="ghost" onClick={done}>
          {t.close}
        </Button>}
      </div>
      <div className={s.options}>
        {runtime.roster.map((person) => {
          const selected = ids.includes(person.id);
          const role =
            person.id === runtime.coordinatorId ? t.officer : person.lead ? t.lead : person.role;
          return (
            <Button
              key={person.id}
              className={s.person}
              variant="ghost"
              disabled={locked || (!selected && !person.route)}
              aria-pressed={selected}
              onClick={() =>
                change(selected ? ids.filter((id) => id !== person.id) : [...ids, person.id])
              }
            >
              <Avatar id={person.id} name={person.name} runtime={runtime} />
              <span>
                <strong>{person.name}</strong>
                <small>{person.route ? role : t.off}</small>
              </span>
              {selected ? <Check /> : <Plus />}
            </Button>
          );
        })}
      </div>
      {!available.length && <small>{t.noAgents}</small>}
      {runtime.onConnect && available.length !== runtime.roster.length && (
        <Button onClick={runtime.onConnect}>{t.connect}</Button>
      )}
    </section>
  );
}

