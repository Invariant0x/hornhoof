import { useState, type ReactNode } from "react";
import { Check, ChevronDown, PencilLine, Plus, Search } from "lucide-react";
import { Button, Field, Notice, Select, Checkbox } from "#controls";
import { useCopy, useLocale, type Language } from "#locale";
import type { Member } from "@contract";
import { uid } from "./catalog";
import { profileCopy } from "./profileCopy";
import { profileOf, type Profile } from "./profiles";
import { chosenProfiles, choiceOf, fixedProfile, heldFirst, listedSkills, setProfile, switchSkill } from "./instructions";
import { editSkill, skillIds, type Skill } from "./skills";
import s from "./profile.module.css";

type Draft = { id?: string; label: string; instruction: string };
type Props = { member: Member; patch: (next: Partial<Member>) => void };
const page = 12;

/**
 * The one base of an agent's work: its profiles and skills as checkboxes under one search, each one can be looked at,
 * a skill rewritten as the agent's own and a new one written. A profile is one id (its short instruction goes into the
 * prompt); it copies no skills. It edits the card's draft, saved with the card.
 */
export function InstructionBase({ member, patch, rulesOpen = false, officerId }: Props & { rulesOpen?: boolean; officerId?: string }) {
  const text = useCopy(profileCopy);
  const { language } = useLocale();
  const [query, search] = useState("");
  const [draft, edit] = useState<Draft>();
  const [problem, fail] = useState("");
  const found = choiceOf(member, language, query, officerId);
  function save() {
    if (!draft) return;
    const outcome = editSkill(member, draft, "custom-" + uid(), text.own);
    if (typeof outcome === "string") return fail(text[outcome]);
    patch(outcome);
    edit(undefined);
    fail("");
  }
  const start = (skill?: Skill) => {
    fail("");
    edit(skill ? { id: skill.id, label: skill.label, instruction: skill.instruction } : { label: "", instruction: "" });
  };
  if (draft) return <SkillEditor draft={draft} problem={problem} edit={edit} save={save} />;
  return (
    <div className={s.base}>
      <div className={s.find}>
        <Search aria-hidden />
        <input
          type="search"
          placeholder={text.search}
          aria-label={text.search}
          value={query}
          onChange={(e) => search(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && e.preventDefault()}
        />
      </div>
      <Profiles member={member} patch={patch} profiles={found.profiles} language={language} officerId={officerId} />
      <Skills member={member} patch={patch} skills={found.skills} start={start} searching={!!query.trim()} initiallyOpen={rulesOpen} />
      {!found.profiles.length && !found.skills.length && <p className={s.hint}>{text.noResults}</p>}
    </div>
  );
}

function Profiles({ member, patch, profiles, language, officerId }: Props & { profiles: Profile[]; language: Language; officerId?: string }) {
  const text = useCopy(profileCopy);
  const held = chosenProfiles(member, officerId);
  if (!profiles.length) return null;
  return (
    <section className={s.choices} aria-label={text.profiles}>
      <h4>{text.profiles}</h4>
      <p className={s.example}>{text.profilesExample}</p>
      {heldFirst(profiles, (profile) => held.includes(profile.id)).map((profile) => {
        const on = held.includes(profile.id);
        return (
          <Choice
            key={profile.id}
            name={profile[language][0] ?? profile.id}
            checked={on}
            fixed={fixedProfile(profile)}
            toggle={() => patch(setProfile(member, profile, !on))}
            detail={[profile[language][1], profile[language][2], profile[language][3]].join("\n\n")}
          />
        );
      })}
    </section>
  );
}

/** The specific rules: a row of its own, folded by default; open, or while a search finds rules, they are listed with
 * what the agent holds first. */
function Skills({ searching, initiallyOpen, ...props }: Props & { skills: Skill[]; start: (skill?: Skill) => void; searching: boolean; initiallyOpen: boolean }) {
  const text = useCopy(profileCopy);
  const [open, show] = useState(initiallyOpen);
  const held = skillIds(props.member).filter((id) => props.skills.some((skill) => skill.id === id)).length;
  return (
    <section className={s.choices} aria-label={text.rules}>
      <button type="button" className={s.fold} aria-expanded={open} onClick={() => show(!open)}>
        <span>{text.rules}</span>
        <span className={s.count}>{held}</span>
        <ChevronDown aria-hidden />
      </button>
      <p className={s.example}>{text.rulesExample}</p>
      {(open || searching) && <SkillList {...props} />}
    </section>
  );
}

function SkillList({ member, patch, skills, start }: Props & { skills: Skill[]; start: (skill?: Skill) => void }) {
  const text = useCopy(profileCopy);
  const [group, filter] = useState("");
  const [shown, limit] = useState(page);
  const active = skillIds(member);
  const list = heldFirst(
    skills.filter((skill) => !group || group === skill.group),
    (skill) => active.includes(skill.id),
  );
  return (
    <>
      <header>
        <Select
          aria-label={text.all}
          value={group}
          options={[
            { value: "", label: text.all },
            ...Object.entries(text.groups).map(([key, value]) => ({ value: key, label: value })),
            { value: "custom", label: text.mySkills },
          ]}
          onChange={(value) => {
            filter(value);
            limit(page);
          }}
        />
        <Button className={s.compact} variant="ghost" onClick={() => start()}>
          <Plus />
          {text.custom}
        </Button>
      </header>
      {list.slice(0, shown).map((skill) => (
        <Choice
          key={skill.id}
          name={skill.label}
          checked={active.includes(skill.id)}
          toggle={() => patch({ skills: switchSkill(member, skill.id) })}
          detail={skill.instruction || text.legacy}
          edit={() => start(skill)}
        />
      ))}
      {shown < list.length && (
        <Button variant="ghost" className={s.compact} onClick={() => limit(shown + page)}>
          {text.more}
        </Button>
      )}
    </>
  );
}

/** One profile or skill: a checkbox with its name, a button that shows what it asks, and for a skill an edit button. */
function Choice(props: { name: string; checked: boolean; fixed?: boolean; toggle: () => void; detail: string; edit?: () => void }) {
  const text = useCopy(profileCopy);
  const [open, show] = useState(false);
  return (
    <div className={s.choice}>
      <Checkbox title={props.fixed ? text.fixed : undefined} checked={props.checked} disabled={props.fixed} onChange={props.toggle}>
        <span>{props.name}</span>
      </Checkbox>
      <Button variant="ghost" className={s.toggle} aria-expanded={open} aria-label={text.view + " · " + props.name} onClick={() => show(!open)}>
        <ChevronDown />
      </Button>
      {props.edit && (
        <Button variant="ghost" className={s.toggle} aria-label={text.edit + " · " + props.name} onClick={props.edit}>
          <PencilLine />
        </Button>
      )}
      {open && <p className={s.preview}>{props.detail}</p>}
    </div>
  );
}

/** One skill being written: its name and its instructions. */
function SkillEditor({ draft, problem, edit, save }: { draft: Draft; problem: string; edit: (next?: Draft) => void; save: () => void }) {
  const text = useCopy(profileCopy);
  return (
    <div className={s.custom}>
      <Field
        label={text.skillName}
        maxLength={80}
        autoComplete="off"
        value={draft.label}
        onChange={(e) => edit({ ...draft, label: e.target.value })}
        onKeyDown={(e) => e.key === "Enter" && e.preventDefault()}
      />
      <Field
        multiline
        label={text.description}
        rows={5}
        value={draft.instruction}
        maxLength={2400}
        placeholder={text.instructionHint}
        onChange={(e) => edit({ ...draft, instruction: e.target.value })}
      />
      <Notice error>{problem}</Notice>
      <div className={s.buttons}>
        <Button className={s.secondary} onClick={() => edit(undefined)}>
          {text.cancel}
        </Button>
        <Button className={s.confirm} variant="primary" onClick={save}>
          <Check />
          {text.saveSkill}
        </Button>
      </div>
    </div>
  );
}

/** A removed or paused agent's profiles and skills, as words: nothing to switch. */
export function HeldList({ member, officerId }: { member: Member; officerId?: string }) {
  const text = useCopy(profileCopy);
  const { language } = useLocale();
  const skills = listedSkills(member, language);
  const names = (ids: string[], name: (id: string) => string | undefined) =>
    ids.map(name).filter((x): x is string => !!x);
  const groups: [string, string[]][] = [
    [text.profiles, names(chosenProfiles(member, officerId), (id) => profileOf(id)?.[language][0])],
    [text.rules, names(skillIds(member), (id) => skills.find((skill) => skill.id === id)?.label)],
  ];
  return groups
    .filter(([, list]) => list.length > 0)
    .map(([title, list]): ReactNode => (
      <p key={title} className={s.held}>
        <strong>{title}</strong> {list.join(" · ")}
      </p>
    ));
}
