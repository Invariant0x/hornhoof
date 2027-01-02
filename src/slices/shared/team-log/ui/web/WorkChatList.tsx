import { Fragment, useState } from "react";
import { Users, Plus, MessagesSquare } from "lucide-react";
import { Back, Button, Count, Field, Checkbox, Portrait, SearchField, WorkLine, useAtWork, type Connector } from "#controls";
import { useCopy } from "#locale";
import { localImage, matching, matchingGroups, toggled, type Contact, type Group, type ThreadKey } from "./workChatState";
import { Connectors } from "./Connectors";
import { workChatCopy } from "./workChatCopy";
import s from "./workChat.module.css";

export function Face({ contact, working }: { contact: Contact; working?: boolean }) {
  return (
    <Portrait name={contact.name} image={localImage(contact.image) ? contact.image : undefined} position={contact.position}
      sheet={contact.avatar === undefined ? "300%" : "500%"} online={contact.online} working={working} className={s.face} />
  );
}

export type CreateGroup = (draft: { name: string; members: string[]; departmentIds: string[] }) => Promise<string>;
type ListProps = {
  onCreateGroup?: CreateGroup;
  contacts: Readonly<Record<string, Contact>>;
  groups?: Readonly<Record<string, Group>>;
  open?: ThreadKey;
  onPick: (key: ThreadKey) => void;
  onConnect?: () => void;
  connectors?: readonly Connector[];
  unread?: Readonly<Record<string, number>>;
};

export function ContactList(p: ListProps) {
  const t = useCopy(workChatCopy);
  const [query, setQuery] = useState("");
  const [creating, create] = useState(false);
  if (creating && p.onCreateGroup) return <NewGroup {...p} submit={p.onCreateGroup} cancel={() => create(false)} />;
  return (
    <aside className={s.list} aria-label={t.agents} data-focus="list">
      <SearchField value={query} onChange={setQuery} label={t.search} />
      <Connectors list={p.connectors} />
      <div className={s.people}>
        {p.groups && <Groups {...p} groups={p.groups} query={query} />}
        <Agents {...p} query={query} />
      </div>
      <div className={s.listFoot}>
        {p.onCreateGroup && <Button onClick={() => create(true)}><Users />{t.newGroup}</Button>}
        {p.onConnect && <Button onClick={p.onConnect}><Plus />{t.connect}</Button>}
      </div>
    </aside>
  );
}

function Groups(p: ListProps & { groups: Readonly<Record<string, Group>>; query: string }) {
  const t = useCopy(workChatCopy);
  const ids = matchingGroups(p.groups, p.contacts, p.query);
  if (!ids.length) return null;
  return (
    <section aria-label={t.groups}>
      <h3 className={s.section}>{t.groups}</h3>
      <ul className={s.rows}>
        {ids.map((id) => {
          const current = p.open?.kind === "group" && p.open.id === id;
          const waiting = p.unread?.["group:" + id];
          return (
            <li key={id} className={s.person} data-current={current || undefined}>
              <button type="button" className={s.pick} aria-current={current || undefined} aria-description={waiting ? t.unread(waiting) : undefined}
                onClick={() => p.onPick({ kind: "group", id })}>
                <Portrait name="" className={s.face}><MessagesSquare /></Portrait>
                <span className={s.who}>
                  <strong>{p.groups[id]?.name}</strong>
                  <small>{t.members(p.groups[id]?.members.length ?? 0)}</small>
                </span>
                {!!waiting && <Count value={waiting} />}
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

function Agents(p: ListProps & { query: string }) {
  const t = useCopy(workChatCopy);
  const ids = matching(p.contacts, p.query);
  const none = Object.keys(p.contacts).length === 0;
  // Agents stand under their person; those without one come first, so that no heading seems to own them.
  const owners = new Map(ids.flatMap((id) => {
    const person = p.contacts[id]?.person;
    return person ? [[person.id, person.name] as const] : [];
  }));
  const row = (id: string, owned = false) => {
    const contact = p.contacts[id];
    const current = p.open?.kind === "direct" && p.open.id === id;
    return contact ? <Row key={id} {...p} id={id} contact={contact} current={current} owned={owned} /> : null;
  };
  return (
    <section aria-label={t.agents}>
      {p.groups && <h3 className={s.section}>{t.agents}</h3>}
      <ul className={s.rows}>
        {ids.filter((id) => !p.contacts[id]?.person).map((id) => row(id))}
        {[...owners].map(([owner, name]) => (
          <Fragment key={owner}>
            <li className={s.owner}>{name}</li>
            {ids.filter((id) => p.contacts[id]?.person?.id === owner).map((id) => row(id, true))}
          </Fragment>
        ))}
      </ul>
      {(none || !ids.length) && <p className={s.hint}>{none ? t.noAgents : t.noMatch}</p>}
    </section>
  );
}

function NewGroup(p: ListProps & { submit: CreateGroup; cancel: () => void }) {
  const t = useCopy(workChatCopy);
  const [name, rename] = useState("");
  const [departments, choose] = useState<string[]>([]);
  const [busy, wait] = useState(false);
  const [error, fail] = useState(false);
  const [ticks, tick] = useState<string[]>([]);
  const teams = Object.entries(p.groups ?? {}).filter(([id]) => id !== "crew" && !id.startsWith("room-"));
  const members = ticks.filter((id) => p.contacts[id]);
  const submit = async () => {
    if (busy || !name.trim() || !(members.length || departments.length)) return;
    wait(true);
    try {
      const id = await p.submit({ name: name.trim(), members, departmentIds: departments });
      p.cancel();
      p.onPick({ kind: "group", id });
    } catch {
      fail(true);
      wait(false);
    }
  };
  return (
    <aside className={s.list} aria-label={t.newGroup} data-focus="list">
      <Back label={t.back} disabled={busy} onClick={p.cancel} />
      <Field label={t.groupName} value={name} maxLength={80} disabled={busy} onChange={(e) => rename(e.target.value)} />
      <div className={s.people}>
        {teams.length > 0 && <h3 className={s.section}>{t.departments}</h3>}
        {teams.map(([id, group]) => (
          <Checkbox key={id} className={s.choice} checked={departments.includes(id)}
            onChange={() => choose(departments.includes(id) ? departments.filter((d) => d !== id) : [...departments, id])}>
            {group.name}
          </Checkbox>
        ))}
        <h3 className={s.section}>{t.agents}</h3>
        {Object.entries(p.contacts).map(([id, contact]) => (
          <Checkbox key={id} className={s.choice} checked={members.includes(id)}
            onChange={() => tick(toggled(members, id, p.contacts))}>
            <Face contact={contact} />{contact.name}
          </Checkbox>
        ))}
      </div>
      {error && <p role="alert">{t.createFailed}</p>}
      <Button variant="primary" disabled={busy || !name.trim() || !(members.length || departments.length)} onClick={() => void submit()}>
        <Plus />{t.createGroup}
      </Button>
    </aside>
  );
}

type RowProps = ListProps & { id: string; contact: Contact; current: boolean; owned: boolean };

function Row({ id, contact, current, owned, onPick, unread }: RowProps) {
  const t = useCopy(workChatCopy);
  const waiting = unread?.[id];
  const working = useAtWork(id);
  return (
    <li className={s.person} data-working={working || undefined} data-current={current || undefined} data-owned={owned || undefined}>
      <button type="button" className={s.pick} aria-current={current || undefined} aria-description={waiting ? t.unread(waiting) : undefined}
        onClick={() => onPick({ kind: "direct", id })}>
        <Face contact={contact} working={working} />
        <span className={s.who}>
          <strong>{contact.name}</strong>
          <small>{working ? <WorkLine of={id} task={contact.task} /> : contact.role}</small>
        </span>
        {!!waiting && <Count value={waiting} />}
      </button>
    </li>
  );
}

export function BackButton({ onBack }: { onBack: () => void }) {
  const t = useCopy(workChatCopy);
  return <Back compact label={t.back} className={s.back} onClick={onBack} />;
}
