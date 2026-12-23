import { useCopy } from "#locale";
import { Button, CutFrame } from "#controls";
import { Check, Plus, Users } from "lucide-react";
import { copy } from "./copy";
import type { Runtime } from "./meeting";
import s from "./meeting.module.css";

export function Avatar({ id, name, runtime }: { id: string; name: string; runtime: Runtime }) {
  const person = runtime.directory?.members.find((p) => p.id === id);
  const profile = runtime.profiles?.[id];
  const image = person?.photo ?? profile?.image;
  const position = person?.photo ? undefined : profile?.position;
  const initials = name
    .trim()
    .split(/\s+/)
    .slice(0, 2)
    .map((n) => Array.from(n)[0])
    .join("")
    .toUpperCase();
  const local = image && /^(data:image\/(?:png|webp|jpeg);base64,|blob:|\/(?!\/)|\.\/)/i.test(image);
  return (
    <CutFrame className={s.avatar} aria-hidden>
      {local ? (
        <span
          style={{
            backgroundImage: "url(" + JSON.stringify(image) + ")",
            backgroundPosition: position ?? "center",
            backgroundSize: position
              ? person?.avatar === undefined
                ? "300% 300%"
                : "500% 500%"
              : "cover",
          }}
        />
      ) : (
        initials || "·"
      )}
    </CutFrame>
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

