import { canReportTo } from "./staffing";
import { candidate } from "./avatars";
import { useContext, useEffect, useId, useRef, useState, type FormEvent } from "react";
import type { CrewPanelProps, Directory, Member, ModelOption } from "@contract";
import {
  ArrowLeft,
  Camera,
  Check,
  ChevronRight,
  ClipboardList,
  Link2,
  Plus,
  RotateCcw,
  SquareTerminal,
} from "lucide-react";
import { Button, Notice, Select } from "#controls";
import { useCopy, useLocale } from "#locale";
import { connectionCopy } from "./connectCopy";
import { uid, displayName } from "./catalog";
import { bindMember, connectionFor, put } from "./directory";
import {
  compatibleMember,
  dynamicModels,
  effortsFor,
  modelBinding,
  modelsFor,
  normalizeModels,
  thumbnail,
} from "./profile";
import { Portrait, Profiles } from "./Roster";
import { cardActions, localPhoto } from "./profile";
import { availableConnections, canStart, linkIssue, operational } from "./connectionFlow";
import { profileCopy } from "./profileCopy";
import { useCrewCopy } from "./crewCopy";
import { ProviderMark } from "./ProviderMark";
import { skillIds, agentPrompt, maxAgentPrompt } from "./skills";
import Connect from "./Connect";
import { AgentSkills } from "./AgentSkills";
import ui from "./crew.module.css";
import s from "./profile.module.css";

type Props = Pick<
  CrewPanelProps,
  "onLive" | "canLink" | "memberTools" | "memberLife" | "loadModels" | "onTerminal" | "onExclude"
> & {
  data: Directory;
  member?: Member;
  locked: boolean;
  cancel: () => void;
  save: (next: Directory, member: Member) => void;
};

export default function Profile(props: Props) {
  const {
    data,
    member,
    locked: lockedProp,
    save,
    onLive,
    canLink,
    memberTools,
    memberLife,
    loadModels,
    onTerminal,
    onExclude,
  } = props;
  const text = useCopy(profileCopy);
  const crew = useCrewCopy();
  const profiles = useContext(Profiles);
  const profile = member ? profiles[member.id] : undefined;
  const { language } = useLocale();
  const issue = linkIssue(props);
  const warnings = useCopy(connectionCopy);
  const links = availableConnections(data);
  const binding = member ? connectionFor(data, member) : undefined;
  const provider = binding?.provider;
  const usable = operational(data, member, links);
  const [newId] = useState(() => member?.id ?? uid());
  const [suggestion] = useState(() => (member ? undefined : candidate(data)));
  const initial: Member = member
    ? compatibleMember(member, provider)
    : {
        id: newId,
        name: suggestion?.name ?? "",
        avatar: suggestion?.avatar,
        kind: "agent",
        role: "",
      };
  const [draft, set] = useState(initial);
  const [busy, loading] = useState(false);
  const [problem, fail] = useState("");
  const [linking, link] = useState<"profile" | "choose" | "new">("profile");
  const file = useRef<HTMLInputElement>(null);
  const photoId = useId();
  const agent = draft.kind === "agent";
  const limited = agent && !usable && !member?.excluded;
  const [customRole, setCustomRole] = useState(false);
  const [photoOpen, openPhoto] = useState(false);
  const [more, showMore] = useState(() => !!(member?.prompt || member?.skills?.length));
  const actions = cardActions({
    member,
    terminal: !!onTerminal,
    exclude: !!onExclude,
  });
  const excluded = actions.excluded;
  // An excluded member's card is read-only: the data stays, nothing can be changed.
  const locked = lockedProp || excluded;
  const canTerminal = actions.terminal;
  const canExclude = actions.exclude;
  const roles = [...new Set([...text.roles, member?.role].filter((v): v is string => !!v))];
  const managers = data.members.filter((someone) => canReportTo(data.members, newId, someone.id));
  const activeAgent = !!member && agent && usable && profile?.status !== "Покинул экипаж";
  const tools = activeAgent ? memberTools?.(member) : null;
  const life = member ? memberLife?.(member) : null;
  const length = agent && !limited ? agentPrompt(draft, language).length : 0;
  const tooLong = length > maxAgentPrompt;
  const liveBinding = modelBinding(data, member, links);
  const bindingKey = liveBinding && loadModels ? liveBinding.key : "";
  const [catalog, setCatalog] = useState<{
    key: string;
    status: "loading" | "ready" | "error";
    models: readonly ModelOption[];
  }>({ key: "", status: "loading", models: [] });
  const [retryTick, setRetryTick] = useState(0);
  const bindingRef = useRef(liveBinding?.account);
  bindingRef.current = liveBinding?.account;
  useEffect(() => {
    const account = bindingRef.current;
    if (!bindingKey || !loadModels || !account) return;
    const controller = new AbortController();
    setCatalog({ key: bindingKey, status: "loading", models: [] });
    const failCatalog = () =>
      !controller.signal.aborted && setCatalog({ key: bindingKey, status: "error", models: [] });
    try {
      void Promise.resolve(loadModels(account, controller.signal)).then((raw) => {
        if (controller.signal.aborted) return;
        const models = normalizeModels(raw);
        setCatalog({
          key: bindingKey,
          status: models.length ? "ready" : "error",
          models,
        });
      }, failCatalog);
    } catch {
      failCatalog();
    }
    return () => controller.abort();
  }, [bindingKey, loadModels, retryTick]);
  const matched = bindingKey && catalog.key === bindingKey ? catalog : undefined;
  const catalogLoading = !!bindingKey && (!matched || matched.status === "loading");
  const catalogError = !!bindingKey && matched?.status === "error";
  const activeCatalog = matched?.status === "ready" ? matched.models : undefined;
  const isDynamic = dynamicModels(provider);
  const resolvedInitial = compatibleMember(initial, provider, activeCatalog);
  const resolvedDraft = compatibleMember(draft, provider, activeCatalog);
  const dirty = !member || JSON.stringify(resolvedInitial) !== JSON.stringify(resolvedDraft);
  const options = isDynamic ? (activeCatalog ?? []) : modelsFor(provider);
  const levels = effortsFor(provider, resolvedDraft.model, isDynamic ? activeCatalog : undefined);
  const modelValue = resolvedDraft.model ?? "";
  const modelChoices = [
    { value: "", label: text.automatic },
    ...options.map((m) => ({ value: m.id, label: m.name })),
    ...(modelValue && !options.some((m) => m.id === modelValue)
      ? [{ value: modelValue, label: modelValue }]
      : []),
  ];
  const effortValue = resolvedDraft.effort ?? "auto";
  const effortLevels =
    effortValue !== "auto" && !levels.includes(effortValue) ? [...levels, effortValue] : levels;
  const effortChoices = effortLevels.map((key) => ({
    value: key,
    label: text.levels[key] ?? key,
  }));
  function patch(fields: Partial<Member>) {
    set((prev) => {
      const next = { ...prev, ...fields };
      if ("model" in fields && fields.model !== prev.model && isDynamic && !activeCatalog)
        return next.effort ? { ...next, effort: "auto" } : next;
      return compatibleMember(next, provider, activeCatalog);
    });
    fail("");
  }
  async function upload(image?: File) {
    if (!image || locked || busy) return;
    loading(true);
    fail("");
    try {
      const photo = await thumbnail(image);
      const total = data.members.reduce(
        (n, m) => (m.id === member?.id ? n : n + (m.photo?.length ?? 0)),
        photo.length,
      );
      if (total > 1_500_000) return fail(text.noSpace);
      patch({ photo });
    } catch {
      fail(text.photoError);
    } finally {
      loading(false);
    }
  }
  function identity(): Member {
    const replacement =
      !member && draft.avatar !== undefined && data.members.some((m) => m.avatar === draft.avatar)
        ? candidate(data)
        : undefined;
    const proposed = replacement?.avatar ?? draft.avatar;
    const uniqueAvatar = !member && data.members.some((m) => m.avatar === proposed) ? undefined : proposed;
    const value = {
      ...member,
      ...draft,
      avatar: uniqueAvatar,
      id: member?.id ?? newId,
      name: draft.name.trim(),
      role: draft.role.trim() || (agent ? text.agent : text.person),
      managerId:
        agent && draft.managerId && canReportTo(data.members, member?.id ?? newId, draft.managerId)
          ? draft.managerId
          : undefined,
    };
    if (!agent && member) return { ...member, role: value.role };
    return compatibleMember(
      {
        ...value,
        skills: skillIds(value),
        prompt: value.prompt?.trim() || undefined,
      },
      provider,
      activeCatalog,
    );
  }
  function validName() {
    const name = draft.name.trim().normalize("NFKC").toLowerCase();
    if (!name) {
      fail(text.missingName);
      return false;
    }
    if (
      agent &&
      draft.name.trim() !== member?.name &&
      data.members.some((m) => m.id !== member?.id && m.name.trim().normalize("NFKC").toLowerCase() === name)
    ) {
      fail(text.duplicateName);
      return false;
    }
    return true;
  }
  function submit(event: FormEvent) {
    event.preventDefault();
    if (locked || busy || tooLong) return;
    if (!validName()) return;
    if (limited && !member) return begin();
    const value = identity();
    save({ ...data, members: put(data.members, value) }, value);
  }
  function begin() {
    if (locked || busy || !validName()) return;
    if (!links.length && !canStart(props)) return;
    link(links.length ? "choose" : "new");
  }
  if (limited && linking !== "profile") {
    const person = identity();
    const directory = { ...data, members: put(data.members, person) };
    function assign(id: string) {
      const account = links.find((sub) => sub.id === id);
      if (locked || !account) return;
      const linked = bindMember(person, account, connectionFor(data, person));
      save({ ...data, members: put(data.members, linked) }, linked);
      link("profile");
    }
    if (linking === "new" || !links.length)
      return (
        <Connect
          data={directory}
          locked={locked}
          onLive={onLive}
          canLink={canLink}
          targetMemberId={person.id}
          cancel={() => link(links.length ? "choose" : "profile")}
        />
      );
    return (
      <section
        className={s.linkPicker}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.stopPropagation();
            e.preventDefault();
            link("profile");
          }
        }}
      >
        <header>
          <Button variant="ghost" aria-label={text.back} onClick={() => link("profile")}>
            <ArrowLeft />
          </Button>
          <h3>{text.choose}</h3>
        </header>
        <div>
          {links.map((account) => (
            <Button
              key={account.id}
              disabled={locked}
              className={s.account}
              onClick={() => assign(account.id)}
            >
              <ProviderMark provider={account.provider} />
              <span>
                <strong>{displayName(account)}</strong>
                {data.machines.length > 1 && (
                  <small>{data.machines.find((m) => m.id === account.machineId)?.name}</small>
                )}
              </span>
              <ChevronRight />
            </Button>
          ))}
        </div>
        {canStart(props) && (
          <Button className={s.secondary} onClick={() => link("new")} disabled={locked}>
            <Plus />
            {text.newAccount}
          </Button>
        )}
      </section>
    );
  }
  return (
    <>
      <Button variant="ghost" className={ui.back} onClick={props.cancel}>
        <ArrowLeft />
        {crew.back}
      </Button>
      <form className={s.profile} onSubmit={submit} data-limited={limited}>
        <fieldset disabled={locked}>
          <div className={s.top} data-agent={agent}>
            <div className={s.face}>
              <Portrait
                member={draft}
                interactive={activeAgent}
                ignoreFallback={!draft.photo && !!member?.photo && profile?.image === member.photo}
              />
              {agent && (
                <div className={s.photoTools}>
                  <input
                    hidden
                    className={s.file}
                    aria-label={text.changePhoto}
                    type="file"
                    ref={file}
                    accept="image/jpeg,image/png,image/webp"
                    onChange={(e) => {
                      const image = e.target.files?.[0];
                      e.target.value = "";
                      void upload(image);
                    }}
                  />
                  <Button
                    variant="ghost"
                    className={s.compact}
                    disabled={busy || locked}
                    title={text.imageHint}
                    aria-expanded={photoOpen}
                    aria-controls={photoId}
                    onClick={() => openPhoto(!photoOpen)}
                  >
                    <Camera />
                    {busy ? "…" : text.photo}
                  </Button>
                  {photoOpen && (
                    <div id={photoId} className={s.photoPanel} role="group" aria-label={text.photoPanel}>
                      {localPhoto(draft.photo) ? (
                        <img src={localPhoto(draft.photo)} alt={draft.name} />
                      ) : (
                        <small>{text.noPhotoYet}</small>
                      )}
                      <Button
                        variant="ghost"
                        className={s.compact}
                        disabled={busy}
                        aria-label={text.changePhoto}
                        title={text.imageHint}
                        onClick={() => file.current?.click()}
                      >
                        {text.changePhoto}
                      </Button>
                      {draft.photo && (
                        <Button
                          variant="ghost"
                          disabled={busy}
                          className={s.compact}
                          aria-label={text.removePhoto}
                          onClick={() => patch({ photo: undefined })}
                        >
                          <RotateCcw />
                          {text.removePhoto}
                        </Button>
                      )}
                    </div>
                  )}
                </div>
              )}
            </div>
            <div className={s.bio}>
              <div className={s.fields}>
                <label>
                  {agent ? text.agentName : text.name}
                  <input
                    type="text"
                    value={agent ? draft.name : (member?.name ?? draft.name)}
                    readOnly={!agent}
                    maxLength={52}
                    autoComplete="off"
                    placeholder={agent ? text.agentName : text.memberName}
                    onChange={(e) => patch({ name: e.target.value })}
                  />
                </label>
                {!limited &&
                  (agent ? (
                    <>
                      <label>
                        {text.role}
                        <Select
                          aria-label={text.role}
                          disabled={locked}
                          value={customRole ? "" : draft.role}
                          options={[
                            ...roles.map((role) => ({
                              value: role,
                              label: role,
                            })),
                            { value: "", label: text.otherRole },
                          ]}
                          onChange={(value) => {
                            setCustomRole(!value);
                            patch({ role: value });
                          }}
                        />
                      </label>
                      {customRole && (
                        <label>
                          {text.customRole}
                          <input
                            type="text"
                            required
                            value={draft.role}
                            maxLength={72}
                            autoComplete="off"
                            placeholder={text.roleHint}
                            onChange={(e) => patch({ role: e.target.value })}
                          />
                        </label>
                      )}
                      {draft.id !== "mira" && managers.length > 0 && (
                        <label>
                          {text.manager}
                          <Select
                            aria-label={text.manager}
                            disabled={locked}
                            value={
                              managers.some((m) => m.id === draft.managerId) ? (draft.managerId ?? "") : ""
                            }
                            options={[
                              { value: "", label: text.noManager },
                              ...managers.map((m) => ({
                                value: m.id,
                                label: `${m.name} · ${m.role}`,
                              })),
                            ]}
                            onChange={(value) => patch({ managerId: value || undefined })}
                          />
                        </label>
                      )}
                    </>
                  ) : (
                    <label>
                      {text.role}
                      <input
                        type="text"
                        value={draft.role}
                        maxLength={72}
                        autoComplete="off"
                        placeholder={text.roleHint}
                        onChange={(e) => patch({ role: e.target.value })}
                      />
                    </label>
                  ))}
              </div>
              {limited && !links.length && issue && <Notice>{warnings[issue]}</Notice>}
              {limited && (links.length > 0 || !issue) && (
                <Button className={s.confirm} variant="primary" onClick={begin} disabled={busy}>
                  <Link2 />
                  {links.length ? text.choose : text.connect}
                </Button>
              )}
              {member && !limited && (
                <div className={s.task}>
                  <ClipboardList />
                  <div>
                    <span>{excluded ? text.excluded : (profile?.status ?? text.task)}</span>
                    <p>{profile?.task || text.noTask}</p>
                  </div>
                </div>
              )}
            </div>
          </div>
          {agent && !limited && (
            <>
              <div className={s.fields} aria-busy={catalogLoading || undefined}>
                <label>
                  {text.model}
                  <Select
                    aria-label={text.model}
                    disabled={locked || catalogLoading || modelChoices.length <= 1}
                    value={modelValue}
                    options={modelChoices}
                    onChange={(value) => patch({ model: value || undefined })}
                  />
                </label>
                <label>
                  {text.reasoning}
                  <Select
                    aria-label={text.reasoning}
                    disabled={locked || catalogLoading || effortChoices.length <= 1}
                    value={effortValue}
                    options={effortChoices}
                    onChange={(value) => patch({ effort: value as Member["effort"] })}
                  />
                </label>
              </div>
              {catalogError && (
                <div className={s.catalogNote} role="status">
                  <span>{text.modelsUnavailable}</span>
                  <Button
                    variant="ghost"
                    className={s.compact}
                    disabled={locked}
                    onClick={() => setRetryTick((n) => n + 1)}
                  >
                    <RotateCcw />
                    {text.retry}
                  </Button>
                </div>
              )}
              <button type="button" className={s.more} aria-expanded={more} onClick={() => showMore(!more)}>
                <ChevronRight data-open={more} />
                {text.advanced}
              </button>
              {more && (
                <>
                  <label className={s.prompt}>
                    {text.prompt}
                    <textarea
                      value={draft.prompt ?? ""}
                      rows={2}
                      maxLength={8000}
                      placeholder={text.promptHint}
                      onChange={(e) => patch({ prompt: e.target.value })}
                    />
                  </label>
                  <AgentSkills member={draft} patch={patch} />
                </>
              )}
            </>
          )}
        </fieldset>
        <Notice error>{problem}</Notice>

        {!locked && member && (!limited || dirty) && (
          <footer>
            {tooLong && (
              <div className={s.warning}>
                <Notice error>
                  {text.tooLong} ({length.toLocaleString(language)})
                </Notice>
              </div>
            )}
            <Button
              className={ui.button}
              disabled={!dirty || busy}
              onClick={() => {
                set(initial);
                setCustomRole(false);
                fail("");
              }}
            >
              {text.reset}
            </Button>
            <Button
              type="submit"
              variant="primary"
              className={ui.primary}
              disabled={!dirty || busy || tooLong}
            >
              <Check />
              {text.save}
            </Button>
          </footer>
        )}
      </form>
      {excluded && <Notice>{text.excluded}</Notice>}
      {(canTerminal || canExclude) && (
        <div className={s.actions} role="group" aria-label={text.exclude}>
          {canTerminal && (
            <Button onClick={() => member && onTerminal?.(member.id)}>
              <SquareTerminal />
              {text.terminal}
            </Button>
          )}
          {canExclude && (
            <Button
              variant="danger"
              data-danger
              onClick={() => member && onExclude?.(member.id)}
            >
              {text.exclude}
            </Button>
          )}
        </div>
      )}
      {life !== null && life !== undefined && life !== false && (
        <section className={s.memberTools} data-embedded="true" aria-label={text.life}>
          {life}
        </section>
      )}
      {tools !== null && tools !== undefined && tools !== false && (
        <section className={s.memberTools} data-embedded="true" aria-label={text.tools}>
          {tools}
        </section>
      )}
    </>
  );
}
