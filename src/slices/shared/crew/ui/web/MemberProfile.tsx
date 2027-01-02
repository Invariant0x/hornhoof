import { canReportTo } from "./staffing";
import { candidate } from "./avatars";
import { useContext, useEffect, useId, useRef, useState, type FormEvent } from "react";
import type { CrewPanelProps, Directory, Member } from "@contract";
import {
  Camera,
  Check,
  ChevronRight,
  ClipboardList,
  Link2,
  LoaderCircle,
  MessageSquare,
  Monitor,
  Plus,
  RotateCcw,
  SquareTerminal,
  Fingerprint,
} from "lucide-react";
import { Back, Button, Notice, Select, Window, Field, WorkLine, useAtWork } from "#controls";
import { useCopy, useLocale } from "#locale";
import { connectionCopy } from "./connectCopy";
import { officerOf } from "./aboard";
import { randomId } from "#api";
import { displayName } from "./catalog";
import { bindMember, connectionFor, put } from "./directory";
import { ReserveMark } from "./CapControl";
import {
  compatibleMember,
  listedModels,
  modelBinding,
  thumbnail,
} from "./profile";
import { Portrait, Profiles } from "./Roster";
import { cardActions, localPhoto } from "./profile";
import { availableConnections, canStart, linkIssue, operational, unavailable } from "./connectionFlow";
import { profileCopy } from "./profileCopy";
import { useCrewCopy } from "./crewCopy";
import { nameTaken } from "./hiring";
import { dutyFields, dutyOf, vacantDuties, type Duty } from "./duties";
import { ProviderMark } from "./ProviderMark";
import { skillIds, agentPrompt, maxAgentPrompt } from "./skills";
import Connect from "./Connect";
import { MemoryReset } from "./MemoryReset";
import { CardModel } from "./CardModel";
import { readCatalog, type Catalog } from "./catalogRead";
import { Persona } from "./Persona";
import { changedElsewhere, draftOf, edit, elsewhereLine, forget, noEdits, onProvider } from "./draft";
import ui from "./crew.module.css";
import s from "./profile.module.css";

type Props = Pick<
  CrewPanelProps,
  "onLive" | "canLink" | "memberTools" | "personTools" | "memberLife" | "loadModels" | "loadRuntime" | "terminalOpen" | "onTerminal" | "onChat" | "onExclude"
> & {
  data: Directory;
  member?: Member;
  /** F95: the ready role a new agent is being hired for. */
  preset?: Duty;
  repositoryConnected?: boolean;
  locked: boolean;
  cancel: () => void;
  /** Writes the crew; answers `true` once the project keeps it, `false` when it refused. */
  save: (next: Directory, member: Member) => unknown;
};

export default function Profile(props: Props) {
  const {
    data,
    member,
    preset,
    repositoryConnected,
    locked: lockedProp,
    save,
    onLive,
    canLink,
    memberTools,
    personTools,
    memberLife,
    loadModels,
    loadRuntime,
    terminalOpen,
    onTerminal,
    onChat,
    onExclude,
  } = props;
  const text = useCopy(profileCopy);
  const crew = useCrewCopy();
  const profiles = useContext(Profiles);
  const profile = member ? profiles[member.id] : undefined;
  const working = useAtWork(member?.id);
  const { language } = useLocale();
  const issue = linkIssue(props);
  const warnings = useCopy(connectionCopy);
  const links = availableConnections(data);
  const binding = member ? connectionFor(data, member) : undefined;
  const provider = binding?.provider;
  const computer = binding && data.machines.find((m) => m.id === binding.machineId);
  const usable = operational(data, member, links);
  const stopped = unavailable(data, member);
  const [newId] = useState(() => member?.id ?? randomId());
  const [suggestion] = useState(() => (member ? undefined : candidate(data)));
  const initial: Member = member
    ? compatibleMember(member, provider)
    : {
        id: newId,
        name: suggestion?.name ?? "",
        avatar: suggestion?.avatar,
        kind: "agent",
        role: "",
        ...(preset ? dutyFields(data, preset, language) : {}),
      };
  const [stored, setEdits] = useState(noEdits);
  const edits = onProvider(stored, provider);
  if (edits !== stored) setEdits(edits); // the agent moved to another provider while the card was open
  const draft = draftOf(initial, edits);
  const [sending, send] = useState(false);
  const [busy, loading] = useState(false);
  const [problem, fail] = useState("");
  const [linking, link] = useState<"profile" | "choose" | "new">("profile");
  const file = useRef<HTMLInputElement>(null);
  const photoId = useId();
  const agent = draft.kind === "agent";
  const limited = agent && !usable && !member?.excluded;
  // The agent's model and its work instructions: both only for an agent that can run.
  const instructions = agent && !limited;
  const [customRole, setCustomRole] = useState(false);
  const [photoOpen, openPhoto] = useState(false);
  const [personality, showPersonality] = useState(false);
  const actions = cardActions({
    member,
    terminal: !!onTerminal,
    chat: !!onChat,
    exclude: !!onExclude,
  });
  const excluded = actions.excluded;
  // An excluded member's card is read-only: the data stays, nothing can be changed.
  const locked = lockedProp || excluded;
  const canTerminal = actions.terminal;
  const canExclude = actions.exclude;
  // F95: the ready roles a new agent can be hired for.
  const ready = member ? [] : vacantDuties({ ...data, repositoryConnected });
  const readyRole = dutyOf(draft.skills ?? []);
  const roles = [
    ...new Set([...text.roles, member?.role, readyRole?.title[language]].filter((v): v is string => !!v)),
  ];
  const managers = data.members.filter((someone) => canReportTo(data, newId, someone.id));
  const tools = agent && member && !excluded ? memberTools?.(member) : null;
  const own = !agent && member && !excluded ? personTools?.(member) : null;
  const life = agent && member && !excluded ? memberLife?.(member) : null;
  const length = agent && !limited ? agentPrompt(draft, "en").length : 0;
  const tooLong = length > maxAgentPrompt;
  const liveBinding = modelBinding(data, member, links);
  const bindingKey = liveBinding && loadModels ? liveBinding.key : "";
  const [catalog, setCatalog] = useState<Catalog>({ key: "", status: "loading", models: [] });
  const [retryTick, setRetryTick] = useState(0);
  const bindingRef = useRef(liveBinding?.account);
  bindingRef.current = liveBinding?.account;
  useEffect(() => {
    const account = bindingRef.current;
    if (!bindingKey || !loadModels || !account) return;
    return readCatalog(bindingKey, (signal) => loadModels(account, signal), setCatalog);
  }, [bindingKey, loadModels, retryTick]);
  const matched = bindingKey && catalog.key === bindingKey ? catalog : undefined;
  const catalogLoading = !!bindingKey && (!matched || matched.status === "loading");
  const catalogError = !!bindingKey && matched?.status === "error";
  const activeCatalog = matched?.status === "ready" ? matched.models : undefined;
  const isListed = listedModels(provider);
  const resolvedInitial = compatibleMember(initial, provider, activeCatalog);
  const resolvedDraft = compatibleMember(draft, provider, activeCatalog);
  const dirty = !member || JSON.stringify(resolvedInitial) !== JSON.stringify(resolvedDraft);
  const options = activeCatalog ?? [];
  const elsewhere = member ? changedElsewhere(initial, edits) : [];
  function patch(fields: Partial<Member>) {
    setEdits((kept) => {
      const shown = draftOf(initial, kept);
      let next: Member = { ...shown, ...fields };
      if ("model" in fields && fields.model !== shown.model && isListed && !activeCatalog) {
        if (next.effort) next = { ...next, effort: "auto" };
      } else next = compatibleMember(next, provider, activeCatalog);
      return edit(initial, kept, next, provider);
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
        agent && draft.managerId && canReportTo(data, member?.id ?? newId, draft.managerId)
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
    if (!draft.name.trim()) {
      fail(text.missingName);
      return false;
    }
    if (agent && draft.name.trim() !== member?.name && nameTaken(data, draft.name, member?.id)) {
      fail(text.duplicateName);
      return false;
    }
    return true;
  }
  /** Writes the card. The edits are dropped only once the project has kept them; a refusal leaves them on screen. */
  async function commit(next: Directory, value: Member) {
    const sent = edits;
    send(true);
    const kept = (await save(next, value)) === true;
    send(false);
    if (kept) setEdits((now) => forget(now, sent, value));
    return kept;
  }
  function submit(event: FormEvent) {
    event.preventDefault();
    if (locked || busy || sending || tooLong) return;
    if (!validName()) return;
    if (limited && !member) return begin();
    const value = identity();
    void commit({ ...data, members: put(data.members, value) }, value);
  }
  function begin() {
    if (locked || busy || !validName()) return;
    if (!links.length && !canStart(props)) return;
    link(links.length ? "choose" : "new");
  }
  if (!member && limited && sending) return <div className={ui.approval} role="status"><LoaderCircle aria-hidden />{crew.selecting}</div>;
  if (limited && linking !== "profile") {
    const person = identity();
    const directory = { ...data, members: put(data.members, person) };
    async function assign(id: string) {
      const account = links.find((sub) => sub.id === id);
      if (locked || sending || !account) return;
      if (!validName()) return link("profile");
      const linked = bindMember(person, account, connectionFor(data, person));
      if (await commit({ ...data, members: put(data.members, linked) }, linked)) link("profile");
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
          <Back compact label={text.back} onClick={() => link("profile")} />
          <h3>{text.choose}</h3>
        </header>
        <div>
          {links.map((account) => (
            <Button
              key={account.id}
              disabled={locked || sending}
              className={s.account}
              onClick={() => void assign(account.id)}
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
      <Back className={ui.back} label={crew.back} onClick={props.cancel} />
      <form className={s.profile} onSubmit={submit} data-limited={limited}>
        <fieldset disabled={locked}>
          {ready.length > 0 && (
            <div className={ui.ready} role="group" aria-label={crew.readyRoles}>
              <span>{crew.readyRoles}</span>
              {ready.map((duty) => (
                <Button
                  key={duty.skill}
                  variant="ghost"
                  className={s.compact}
                  aria-pressed={readyRole === duty}
                  title={duty.note[language]}
                  onClick={() => {
                    setCustomRole(false);
                    patch(dutyFields(data, duty, language));
                  }}
                >
                  {duty.title[language]}
                </Button>
              ))}
            </div>
          )}
          <div className={s.top} data-agent={agent}>
            <div className={s.face}>
              <Portrait
                member={draft}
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
                <ReserveMark data={data} member={draft} />
                <Field
                  label={agent ? text.agentName : text.name}
                  type="text"
                  value={agent ? draft.name : (member?.name ?? draft.name)}
                  readOnly={!agent}
                  maxLength={52}
                  autoComplete="off"
                  placeholder={agent ? text.agentName : text.memberName}
                  onChange={(e) => patch({ name: e.target.value })}
                />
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
                        <Field
                          label={text.customRole}
                          type="text"
                          required
                          value={draft.role}
                          maxLength={72}
                          autoComplete="off"
                          placeholder={text.roleHint}
                          onChange={(e) => patch({ role: e.target.value })}
                        />
                      )}
                      {draft.id !== officerOf(data)?.id && managers.length > 0 && (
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
                    <Field
                      label={text.role}
                      type="text"
                      value={draft.role}
                      maxLength={72}
                      autoComplete="off"
                      placeholder={text.roleHint}
                      onChange={(e) => patch({ role: e.target.value })}
                    />
                  ))}
              </div>
              {limited && stopped && <Notice>{text[stopped.reason].replace("{name}", stopped.name)}</Notice>}
              {limited && !links.length && issue && <Notice>{warnings[issue]}</Notice>}
              {limited && (links.length > 0 || !issue) && (
                <Button className={s.confirm} variant="primary" onClick={begin} disabled={busy}>
                  <Link2 />
                  {links.length ? text.choose : text.connect}
                </Button>
              )}
              {member && !limited && (
                <div className={s.task} data-working={working || undefined}>
                  <ClipboardList />
                  <div>
                    {working ? <WorkLine of={member?.id} task={profile?.task} /> : (
                      <>
                        <span>{text.task}</span>
                        <p>{profile?.task || text.noTask}</p>
                      </>
                    )}
                  </div>
                </div>
              )}
            </div>
          </div>
          {instructions && (
            <CardModel
              officer={officerOf(data)?.id === draft.id}
              member={draft}
              provider={provider}
              options={options}
              account={usable ? binding : undefined}
              loadRuntime={loadRuntime}
              terminalOpen={terminalOpen}
              loading={catalogLoading}
              failed={catalogError}
              retry={() => setRetryTick((n) => n + 1)}
              locked={locked}
              patch={patch}
            />
          )}
        </fieldset>
        <Notice error>{problem}</Notice>

        {!locked && member && dirty && (
          <footer>
            {!sending && elsewhere.length > 0 && (
              <div className={s.warning}>
                <Notice>{elsewhereLine(initial, elsewhere, data, language, text)}</Notice>
              </div>
            )}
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
                setEdits(noEdits);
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
              disabled={!dirty || busy || sending || tooLong}
            >
              <Check />
              {text.save}
            </Button>
          </footer>
        )}
      </form>
      {excluded && <Notice>{text.excluded}</Notice>}
      {(actions.chat || canTerminal || life || computer) && (
        <div className={s.actions} role="group" aria-label={text.tools}>
          {actions.chat && (
            <Button onClick={() => member && onChat?.(member.id)}>
              <MessageSquare />
              {text.chat}
            </Button>
          )}
          {canTerminal && (
            <Button onClick={() => member && onTerminal?.(member.id)}>
              <SquareTerminal />
              {text.terminal}
            </Button>
          )}
          {life && (
            <Button type="button" variant="ghost" aria-haspopup="dialog" onClick={() => showPersonality(true)}>
              <Fingerprint />
              {text.life}
            </Button>
          )}
          {computer && (
            <span className={s.computer} title={crew.machine}>
              <Monitor aria-hidden />
              {computer.name}
            </span>
          )}
        </div>
      )}
      {life && personality && (
        <Window title={draft.name + " · " + text.life} size="note" onClose={() => showPersonality(false)}>
          {life}
        </Window>
      )}
      {own}
      {(!!tools || instructions) && (
        <section className={s.memberTools} data-embedded="true" aria-label={text.tools}>
          {tools}
          {instructions && <Persona member={draft} patch={patch} locked={locked} officerId={officerOf(data)?.id ?? ""} />}
        </section>
      )}
      {canExclude && (
        <div className={s.actions}>
          {member && agent && canLink && <MemoryReset key={member.id} member={member} disabled={locked || sending} />}
          <Button variant="ghost" data-danger onClick={() => member && onExclude?.(member.id)}>
            {text.exclude}
          </Button>
        </div>
      )}
    </>
  );
}
