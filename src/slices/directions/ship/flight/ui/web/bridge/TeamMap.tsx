import { useEffect, useMemo, useRef, useState } from "react";
import { Building2, ChevronDown, ChevronRight, Network } from "lucide-react";
import { resolvePortrait } from "./Dialog";
import { Back, CutFrame, Portrait, SearchField, Tabs, Window, WorkLine, useAtWork } from "#controls";
import { useCopy } from "#locale";
import { ARCHITECT_SKILL, DUTIES } from "../../../../../../shared/crew/ui/web";
import { tr } from "./labels";
import { mapText as t } from "./teamMapLabels";
import { matchingBranches, teamGraph, type Branch, type Person, type Team, type TeamSource } from "./teamGraph";
import type { Contact } from "./communications";
import type { Directory } from "@contract";
import s from "./TeamMap.module.css";

type Props = TeamSource & {
  teamDirectory: Directory;
  contacts: Record<string, Contact>;
  motion: boolean;
  close: () => void;
};

type TreeOptions = {
  team: Team;
  selected: string | undefined;
  select: (key: string) => void;
  searching: boolean;
};

function Face({ person, working }: { person: Person; working: boolean }) {
  const face = person.contact && resolvePortrait(person.contact);
  return <Portrait className={s.portrait} name={person.name} working={working}
    image={face?.kind === "image" ? face.src : face?.kind === "sprite" ? face.image : undefined}
    position={face?.kind === "sprite" ? face.position : undefined}
    sheet={face?.kind === "sprite" && face.size ? "500%" : "300%"} />;
}

const reviewerTitle = DUTIES.find((duty) => duty.skill === ARCHITECT_SKILL)!.title;

function unitName(branch: Branch, team: Team) {
  const lead = branch.department?.leadId;
  const name = lead && team.people.get(lead)?.name;
  return name ? t("Ответственный") + " · " + name : t("Нет ответственного");
}

function PersonLabel({ person }: { person: Person }) {
  const { contact, name, role, service, model } = person;
  const setting = model && model !== "auto" ? model : service;
  const status = contact?.task;
  const duty = useCopy(reviewerTitle);
  const working = useAtWork(person.id);
  return (
    <>
      <Face person={person} working={working} />
      <span className={s.copy}>
        <strong title={name}>{name}</strong>
        <small title={role}>{role}</small>
        {person.reviewer && !Object.values(reviewerTitle).includes(role) && <small className={s.reviewer}>{duty}</small>}
      </span>
      {contact && (
        <span className={s.work} data-working={working || undefined} data-away={!contact.online}>
          {working ? <WorkLine of={person.id} task={status} /> : (
            <>
              <i aria-hidden />
              <span>{status || (contact.online ? setting || t("Без активной задачи") : t("Подписка отключена"))}</span>
            </>
          )}
        </span>
      )}
    </>
  );
}

function BranchView({ item, options }: { item: Branch; options: TreeOptions }) {
  const [folded, fold] = useState(false);
  const { person, children, key, department } = item;
  const label = person?.name ?? department?.name ?? t("Без отдела");
  const expanded = !folded || options.searching;
  const chosen = options.selected === key;
  return (
    <li className={s.branch} data-edge={item.link} data-selected={chosen}>
      <CutFrame as="div" className={s.node} data-kind={person?.kind ?? "department"}>
        <button className={s.card} type="button" aria-pressed={chosen} onClick={() => options.select(key)}>
          {person ? <PersonLabel person={person} /> : (
            <span className={s.copy}>
              <strong title={label}>{label}</strong>
              <small>{unitName(item, options.team)}</small>
            </span>
          )}
        </button>
        {children.length > 0 && !options.searching && (
          <button
            type="button"
            className={s.toggle}
            aria-expanded={expanded}
            aria-label={(expanded ? t("Свернуть ветвь") : t("Развернуть ветвь")) + " · " + label}
            onClick={() => fold(!folded)}
          >
            {children.length}
            {expanded ? <ChevronDown /> : <ChevronRight />}
          </button>
        )}
      </CutFrame>
      {children.length > 0 && expanded && (
        <ul className={s.children}>
          {children.map((child) => <BranchView item={child} options={options} key={child.key} />)}
        </ul>
      )}
    </li>
  );
}

function Details({ person, team }: { person: Person; team: Team }) {
  const working = useAtWork(person.id);
  const manager = person.managerId && team.people.get(person.managerId);
  const owner = person.ownerId && team.people.get(person.ownerId);
  const unit = team.departments.find((d) => d.id === person.department);
  const lead = unit?.leadId && team.people.get(unit.leadId);
  const model = person.model && person.model !== "auto" ? person.model : undefined;
  return (
    <div className={s.details} aria-live="polite">
      <b>{person.name}</b>
      {unit && <span>{unit.name}</span>}
      {lead && <span>{t("Ответственный")} · {lead.name}</span>}
      {owner && <span>{t("Владелец подписки")} · {owner.name}</span>}
      {manager && <span>{t("Руководитель")} · {manager.name}</span>}
      {person.service && <span>{[person.service, model].filter(Boolean).join(" · ")}</span>}
      {working ? <WorkLine of={person.id} task={person.contact?.task} />
        : person.kind === "agent" && <span>{person.contact?.task || t("Без активной задачи")}</span>}
    </div>
  );
}

function Footer({ team, selected, units }: { team: Team; selected?: string; units: boolean }) {
  const person = selected?.startsWith("member:") && team.people.get(selected.slice(7));
  if (person) return <Details person={person} team={team} />;
  const unit = units && team.byDepartment.find((branch) => branch.key === selected);
  if (unit) {
    return (
      <div className={s.details} aria-live="polite">
        <b>{unit.department?.name ?? t("Без отдела")}</b>
        <span>{unitName(unit, team)}</span>
        <span>{t("Участники")} · {unit.children.length}</span>
      </div>
    );
  }
  return (
    <div className={s.legend}>
      {!units && <><span>{t("Владелец подписки")}</span><span>{t("Руководитель")}</span></>}
      {units && <span>{t("Участники")}</span>}
    </div>
  );
}

export function TeamMap({ teamDirectory, teamDepartments, contacts, close, motion }: Props) {
  const [units, showUnits] = useState(false);
  const [search, find] = useState("");
  const [selected, select] = useState<string>();
  const viewport = useRef<HTMLDivElement>(null);
  const exit = useRef<HTMLButtonElement>(null);
  const team = useMemo(() => teamGraph(teamDirectory, contacts, teamDepartments),
    [teamDirectory, contacts, teamDepartments]);
  const canSearch = team.people.size > 5;
  const query = canSearch ? search.trim() : "";
  const branches = matchingBranches(units ? team.byDepartment : team.roots, query);
  const options = { team, selected, select: (id: string) => select(id === selected ? undefined : id), searching: !!query };

  useEffect(() => {
    const previous = document.activeElement;
    exit.current?.focus({ preventScroll: true });
    return () => {
      if (previous instanceof HTMLElement && previous.isConnected) previous.focus({ preventScroll: true });
    };
  }, []);
  useEffect(() => {
    if (viewport.current) {
      viewport.current.scrollTop = 0;
      viewport.current.scrollLeft = 0;
    }
    select(undefined);
  }, [units, query]);

  return (
    <Window title={tr("Карта команды")} onClose={close}>
      <div className={s.map} data-motion={motion}>
        <header className={s.bar}>
          <Tabs className={s.switcher} aria-label={tr("Карта команды")}>
            <button type="button" aria-pressed={!units} onClick={() => showUnits(false)}><Network aria-hidden />{t("Связи")}</button>
            <button type="button" aria-pressed={units} onClick={() => showUnits(true)}><Building2 aria-hidden />{t("Отделы")}</button>
          </Tabs>
          {canSearch && <SearchField className={s.search} value={search} onChange={find} label={t("Найти в команде")} />}
          <Back className={s.close} ref={exit} label={tr("Мостик")} onClick={close} />
        </header>
        <div ref={viewport} className={s.viewport}>
          {branches.length ? (
            <ul key={String(units)} className={s.forest}>
              {branches.map((item) => <BranchView key={item.key} item={item} options={options} />)}
            </ul>
          ) : <p role="status">{query ? t("Ничего не найдено") : t("В команде пока нет агентов")}</p>}
        </div>
        <Footer team={team} selected={selected} units={units} />
      </div>
    </Window>
  );
}
