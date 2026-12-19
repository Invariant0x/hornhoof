import { useState } from "react";
import { Check, ChevronDown, Plus, Search, X } from "lucide-react";
import { Button, Field, Notice, Select } from "#controls";
import { useCopy, useLocale } from "#locale";
import type { Member } from "@contract";
import { uid } from "./catalog";
import { profileCopy } from "./profileCopy";
import { listSkills, matchesSkill, skillIds, reservedSkillName, maxCustomSkills } from "./skills";
import s from "./profile.module.css";

function preview(value: string) {
  const cut = Array.from(value);
  return cut.length <= 240 ? value : cut.slice(0, 237).join("").trimEnd() + "…";
}

export function AgentSkills({
  member,
  patch,
}: {
  member: Member;
  patch: (next: Partial<Member>) => void;
}) {
  const text = useCopy(profileCopy);
  const { language } = useLocale();
  const [mode, setMode] = useState<"closed" | "search" | "add">("closed");
  const [query, search] = useState("");
  const [group, filter] = useState("");
  const [shown, limit] = useState(6);
  const [expanded, expand] = useState("");
  const [label, name] = useState("");
  const [instruction, describe] = useState("");
  const [problem, fail] = useState("");
  const active = skillIds(member);
  const all = listSkills(member, language);
  const selected = active.map((id) => all.find((skill) => skill.id === id)!);
  const results = all.filter((skill) => (!group || group === skill.group) && matchesSkill(skill, query));
  const toggle = (id: string) =>
    patch({ skills: active.includes(id) ? active.filter((x) => x !== id) : [...active, id] });
  function add() {
    if (!label.trim() || !instruction.trim()) return fail(text.missing);
    if ((member.customSkills?.length ?? 0) >= maxCustomSkills) return fail(text.maxCustom);
    if (reservedSkillName(member, label)) return fail(text.duplicate);
    const skill = { id: "custom-" + uid(), label: label.trim(), instruction: instruction.trim() };
    if (all.some((entry) => entry.id === skill.id)) return fail(text.duplicate);
    patch({ skills: [...active, skill.id], customSkills: [...(member.customSkills ?? []), skill] });
    setMode("closed");
    name("");
    describe("");
    fail("");
    expand(skill.id);
  }
  return (
    <section className={s.skills}>
      <header>
        <h4>
          {text.skills}
          <span>{active.length}</span>
        </h4>
        <Button
          className={s.compact}
          variant="ghost"
          aria-expanded={mode === "add"}
          onClick={() => setMode(mode === "add" ? "closed" : "add")}
        >
          {mode === "add" ? <X /> : <Plus />}
          {text.custom}
        </Button>
      </header>
      {selected.length > 0 && (
        <div className={s.chips}>
          {selected.map((skill) => (
            <span key={skill.id}>
              <button
                type="button"
                aria-expanded={expanded === skill.id}
                onClick={() => expand(expanded === skill.id ? "" : skill.id)}
              >
                {skill.label}
                <ChevronDown />
              </button>
              <button
                type="button"
                aria-label={text.disable + " · " + skill.label}
                onClick={() => toggle(skill.id)}
              >
                <X />
              </button>
            </span>
          ))}
        </div>
      )}
      {selected
        .filter((skill) => skill.id === expanded)
        .map((skill) => (
          <p className={s.preview} key={skill.id}>
            {preview(skill.instruction) || text.legacy}
          </p>
        ))}
      {mode === "add" ? (
        <div className={s.custom}>
          <Field
            label={text.skillName}
            maxLength={80}
            autoComplete="off"
            value={label}
            onChange={(e) => {
              name(e.target.value);
              fail("");
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") e.preventDefault();
            }}
          />
          <label>
            {text.description}
            <textarea
              rows={3}
              value={instruction}
              maxLength={2400}
              placeholder={text.instructionHint}
              onChange={(e) => {
                describe(e.target.value);
                fail("");
              }}
            />
          </label>
          <Notice error>{problem}</Notice>
          <div className={s.buttons}>
            <Button className={s.secondary} onClick={() => setMode("closed")}>
              {text.cancel}
            </Button>
            <Button className={s.confirm} variant="primary" onClick={add}>
              <Plus />
              {text.add}
            </Button>
          </div>
        </div>
      ) : (
        <>
          <div className={s.find}>
            <Search aria-hidden />
            <input
              type="search"
              placeholder={text.search}
              aria-label={text.search}
              value={query}
              onFocus={() => setMode("search")}
              onChange={(e) => {
                setMode("search");
                search(e.target.value);
                limit(6);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") e.preventDefault();
                if (e.key === "Escape") {
                  e.stopPropagation();
                  setMode("closed");
                }
              }}
            />
            <Button
              variant="ghost"
              aria-label={mode === "search" ? text.hide : text.browse}
              aria-expanded={mode === "search"}
              onClick={() => setMode(mode === "search" ? "closed" : "search")}
            >
              <ChevronDown />
            </Button>
          </div>
          {mode === "search" && (
            <div className={s.catalog}>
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
                  limit(6);
                }}
              />
              {results.slice(0, shown).map((skill) => {
                const enabled = active.includes(skill.id);
                return (
                  <div key={skill.id} className={s.skillRow}>
                    <details>
                      <summary>
                        {skill.label}
                        <ChevronDown />
                      </summary>
                      <p>{skill.instruction || text.legacy}</p>
                    </details>
                    <Button
                      variant="ghost"
                      className={s.toggle}
                      aria-pressed={enabled}
                      aria-label={(enabled ? text.disable : text.enable) + " · " + skill.label}
                      onClick={() => toggle(skill.id)}
                    >
                      {enabled ? <Check /> : <Plus />}
                    </Button>
                  </div>
                );
              })}
              {!results.length && <p>{text.noResults}</p>}
              {shown < results.length && (
                <Button variant="ghost" className={s.compact} onClick={() => limit(shown + 6)}>
                  {text.more}
                </Button>
              )}
            </div>
          )}
        </>
      )}
    </section>
  );
}
