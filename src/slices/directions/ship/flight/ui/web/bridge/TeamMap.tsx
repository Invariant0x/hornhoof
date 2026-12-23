import { useEffect, useMemo, useRef, useState } from "react";
import { ArrowLeft, Building2, ChevronDown, ChevronRight, Network, Search } from "lucide-react";
import { resolvePortrait } from "./Dialog";
import { Window } from "#controls";
import { tr } from "./labels";
import { mapText as t } from "./teamMapLabels";
import { matchingBranches, teamGraph, type Branch, type Person, type Review, type Team, type TeamSource } from "./teamGraph";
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

function Portrait({ person }: { person: Person }) {
  const face = person.contact && resolvePortrait(person.contact);
  if (face?.kind === "image") return <img className={s.portrait} src={face.src} alt="" />;
  if (face?.kind === "sprite") {
    return <span className={s.portrait} aria-hidden style={{
      backgroundImage: "url(" + face.image + ")", backgroundPosition: face.position, backgroundSize: face.size,
    }} />;
  }
  const initials = person.name.trim().split(/\s+/u).slice(0, 2).map((word) => Array.from(word)[0]).join("");
  return <span className={s.portrait} aria-hidden>{initials.toUpperCase()}</span>;
}

function reviewLabel(status: Review["status"]) {
  const titles = {
    assigned: "Проверка назначена",
    reviewing: "Идёт проверка",
    changes: "Нужны исправления",
    approved: "Проверка пройдена",
  } as const;
  return t(titles[status]);
}

function unitName(branch: Branch, team: Team) {
  const lead = branch.department?.leadId;
  const name = lead && team.people.get(lead)?.name;
  return name ? t("Ответственный") + " · " + name : t("Нет ответственного");
}

function PersonLabel({ person }: { person: Person }) {
  const { contact, name, role, service, model, review } = person;
  const setting = model && model !== "auto" ? model : service;
  const status = review ? reviewLabel(review.status) : contact?.task;
  return (
    <>
      <Portrait person={person} />
      <span className={s.copy}>
        <strong title={name}>{name}</strong>
        <small title={role}>{role}</small>
      </span>
      {contact && (
        <span className={s.work} data-active={!!status} data-away={!contact.online}>
          <i aria-hidden />
          <span>{status || (contact.online ? setting || t("Без активной задачи") : t("Подписка отключена"))}</span>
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
      <div className={s.node} data-kind={person?.kind ?? "department"}>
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
      </div>
      {children.length > 0 && expanded && (
        <ul className={s.children}>
          {children.map((child) => <BranchView item={child} options={options} key={child.key} />)}
        </ul>
      )}
    </li>
  );
}

function Details({ person, team }: { person: Person; team: Team }) {
  const manager = person.managerId && team.people.get(person.managerId);
  const owner = person.ownerId && team.people.get(person.ownerId);
  const unit = team.departments.find((d) => d.id === person.department);
  const reviewer = person.review && team.people.get(person.review.reviewerId);
  const lead = unit?.leadId && team.people.get(unit.leadId);
  const model = person.model && person.model !== "auto" ? person.model : undefined;
  return (
    <div className={s.details} aria-live="polite">
      <b>{person.name}</b>
      {unit && <span>{unit.name}</span>}
      {lead && <span>{t("Ответственный")} · {lead.name}</span>}
      {owner && <span>{t("Владелец подписки")} · {owner.name}</span>}
      {manager && <span>{t("Руководитель")} · {manager.name}</span>}
      {reviewer && <span>{t("Проверяет")} · {reviewer.name}</span>}
      {person.service && <span>{[person.service, model].filter(Boolean).join(" · ")}</span>}
      {person.kind === "agent" && <span>{person.contact?.task || t("Без активной задачи")}</span>}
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

export function TeamMap({ teamDirectory, teamDepartments, teamReviews, contacts, close, motion }: Props) {
  const [units, showUnits] = useState(false);
  const [search, find] = useState("");
  const [selected, select] = useState<string>();
  const viewport = useRef<HTMLDivElement>(null);
  const exit = useRef<HTMLButtonElement>(null);
  const team = useMemo(() => teamGraph(teamDirectory, contacts, teamDepartments, teamReviews),
    [teamDirectory, contacts, teamDepartments, teamReviews]);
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
          <div className={s.switcher} role="group" aria-label={tr("Карта команды")}>
            <button type="button" aria-pressed={!units} onClick={() => showUnits(false)}><Network aria-hidden />{t("Связи")}</button>
            <button type="button" aria-pressed={units} onClick={() => showUnits(true)}><Building2 aria-hidden />{t("Отделы")}</button>
          </div>
          {canSearch && <label className={s.search}>
            <Search aria-hidden />
            <input type="search" value={search} onChange={(e) => find(e.target.value)} placeholder={t("Найти в команде")} aria-label={t("Найти в команде")} />
          </label>}
          <button type="button" className={s.close} ref={exit} onClick={close}><ArrowLeft aria-hidden />{tr("Мостик")}</button>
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
