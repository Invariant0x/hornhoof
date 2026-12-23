import { useEffect, useRef, useState, type ChangeEvent, type ReactNode, type FormEvent } from "react";
import { ArrowLeft, ArrowRight, X } from "lucide-react";
import { BrandMark, Button, CutFrame, Field, LanguageMenu, Notice } from "#controls";
import { useCopy } from "#locale";
import {
  keepDraft,
  leaveWizard,
  profileSaver,
  readDraft,
  wizardStart,
  type DraftStore,
  type Profile,
  type ProfileProblem,
  type SavedMemory,
} from "./model";
import { introduction } from "./onboarding";
import s from "./Introduction.module.css";

export type { Profile };
export type ExtraStep = {
  title: string;
  render: (back: () => void, next: () => void) => ReactNode;
};
type StepKind = "welcome" | "extra" | "profile" | "connection";
type Props = {
  profile: Profile;
  // Необязательно: портрет приходит от вызывающего кода, когда первый офицер
  // уже назначен. Фиксированного изображения здесь нет.
  portrait?: string;
  initialStep?: 1 | 2 | 3;
  onProfile: (value: Profile) => Promise<void>;
  connection?: (back: () => void) => ReactNode;
  extraStep?: ExtraStep;
  // Оставлено для совместимости вызовов: паспорт корпуса в мастере не показывается,
  // шаг профиля — только имя капитана, почта и название корабля.
  shipDetails?: ReactNode;
  onClose?: () => void;
  // Оставлено для совместимости вызовов: второй фон больше не рисуется.
  background?: boolean;
};

// What the page remembers when the wizard is unmounted and mounted again: the saved form and the save under way.
const remembered: SavedMemory = {};

const noStorage: DraftStore = { getItem: () => null, setItem: () => {}, removeItem: () => {} };

// Where there is no usable sessionStorage the wizard works without a draft.
function pageStorage(): DraftStore {
  try {
    return typeof sessionStorage === "undefined" ? noStorage : sessionStorage;
  } catch {
    return noStorage;
  }
}

/** The page storage and where the wizard opens: the draft, if there is one, is read once, when the wizard is mounted. */
function useWizardStart(profile: Profile, initialStep: 1 | 2 | 3, onClose?: () => void) {
  const [storage] = useState(pageStorage);
  const [start] = useState(() => {
    const begun = wizardStart({ profile, initialStep, draft: readDraft(storage) });
    if (begun.saved) remembered.saved = begun.saved;
    return begun;
  });
  // Leaving the wizard forgets the draft and the page memory first; there is no way to leave without a host that closes it.
  const close = onClose && (() => leaveWizard(storage, onClose, remembered));
  return { storage, start, close };
}

function initialStepKind(initialStep: 1 | 2 | 3): StepKind {
  if (initialStep === 3) return "connection";
  if (initialStep === 2) return "profile";
  return "welcome";
}

function ProfileFields({ data, edit, clear }: { data: Profile; edit: (next: Profile) => void; clear: () => void }) {
  const text = useCopy(introduction);
  const change = (field: keyof Profile) => (e: ChangeEvent<HTMLInputElement>) => {
    clear();
    edit({ ...data, [field]: e.target.value });
  };
  return (
    <>
      <Field
        label={text.name}
        name="name"
        required
        autoComplete="name"
        maxLength={64}
        value={data.name}
        onChange={change("name")}
      />
      <Field
        label={text.email}
        name="email"
        type="email"
        required
        autoComplete="email"
        maxLength={254}
        value={data.email}
        onChange={change("email")}
        placeholder="name@example.com"
      />
      <Field
        label={text.ship}
        name="ship"
        required
        autoComplete="off"
        maxLength={32}
        value={data.ship}
        onChange={change("ship")}
      />
    </>
  );
}

export default function Introduction({
  profile,
  portrait,
  initialStep = 1,
  onProfile,
  connection,
  extraStep,
  onClose,
}: Props) {
  const { storage, start, close } = useWizardStart(profile, initialStep, onClose);
  const [stepKind, setStepKind] = useState<StepKind>(() => initialStepKind(start.step));
  const [data, edit] = useState(start.data);
  const [pending, setPending] = useState(false);
  const [error, report] = useState<ProfileProblem>();
  const dialog = useRef<HTMLDialogElement>(null);
  // The ship name the project already had when the guide opened. A fast second press is answered by the saver.
  const kept = useRef(profile.ship);
  const typed = (next: Profile) => {
    edit(next);
    keepDraft(storage, next, remembered.saved);
  };
  const text = useCopy(introduction);
  const flow: readonly StepKind[] = extraStep
    ? ["welcome", "extra", "profile", "connection"]
    : ["welcome", "profile", "connection"];
  const effectiveKind: StepKind = stepKind === "extra" && !extraStep ? "profile" : stepKind;
  const stepIndex = Math.max(0, flow.indexOf(effectiveKind));
  const stepNumber = stepIndex + 1;
  const totalSteps = flow.length;
  useEffect(() => {
    const element = dialog.current!;
    element.showModal();
    return () => element.close();
  }, []);
  useEffect(() => {
    const current = dialog.current;
    if (!current) return;
    const target = current.querySelector<HTMLElement>(effectiveKind === "profile" ? "input" : "h1");
    target?.focus({ preventScroll: true });
    current.querySelector("section")?.scrollTo(0, 0);
  }, [effectiveKind]);
  const back = () => {
    report(undefined);
    if (effectiveKind === "connection") setStepKind("profile");
    else if (effectiveKind === "profile") setStepKind(extraStep ? "extra" : "welcome");
    else setStepKind("welcome");
  };
  async function submit(e: FormEvent) {
    e.preventDefault();
    report(undefined);
    setPending(true);
    try {
      const save = profileSaver(onProfile, { memory: remembered, storage, kept: kept.current });
      const { next, problem } = await save(data);
      edit(next);
      if (problem) report(problem);
      else if (connection) setStepKind("connection");
    } finally {
      setPending(false);
    }
  }
  const progress = text.step
    .replace("{n}", String(stepNumber))
    .replace("{total}", String(totalSteps));
  const headingTitle =
    effectiveKind === "welcome"
      ? text.title[0]
      : effectiveKind === "extra"
        ? extraStep!.title
        : effectiveKind === "profile"
          ? text.title[1]
          : text.title[2];
  return (
    <CutFrame
      as="dialog"
      className={s.dialog}
      ref={dialog}
      aria-labelledby="setup-title"
      onCancel={(e) => {
        e.preventDefault();
        if (!pending) close?.();
      }}
    >
      <div className={s.panel}>
        <header>
          <div className={s.bar}>
            <span>{text.start}</span>
            <LanguageMenu />
            {close && (
              <button
                type="button"
                className={s.close}
                onClick={close}
                aria-label={text.close}
                disabled={pending}
              >
                <X size={19} />
              </button>
            )}
          </div>
          <div
            className={s.progress}
            style={{ gridTemplateColumns: `repeat(${totalSteps}, 1fr)` }}
            role="progressbar"
            aria-label={text.start}
            aria-valuemin={1}
            aria-valuemax={totalSteps}
            aria-valuenow={stepNumber}
            aria-valuetext={progress}
          >
            {flow.map((kind, index) => (
              <span key={kind} data-done={index + 1 <= stepNumber} />
            ))}
          </div>
        </header>
        <section>
          <div className={s.heading} data-step={stepNumber}>
            {portrait ? (
              <img className={s.portrait} src={portrait} width="88" height="102" alt="" />
            ) : (
              <CutFrame className={s.mark}>
                <BrandMark />
              </CutFrame>
            )}
            <div>
              {effectiveKind === "welcome" && <div className={s.kicker}>{text.officer}</div>}
              <h1 id="setup-title" tabIndex={-1}>
                {headingTitle}
              </h1>
            </div>
          </div>
          {effectiveKind === "welcome" && (
            <>
              <Button
                autoFocus
                variant="primary"
                className={s.start}
                onClick={() => setStepKind(extraStep ? "extra" : "profile")}
              >
                {text.begin}
                <ArrowRight />
              </Button>
            </>
          )}
          {effectiveKind === "extra" && extraStep?.render(back, () => setStepKind("profile"))}
          {effectiveKind === "profile" && (
            <form className={s.form} onSubmit={submit} noValidate>
              <ProfileFields data={data} edit={typed} clear={() => report(undefined)} />
              {error && <Notice error>{text[error]}</Notice>}
              <div className={s.actions}>
                <Button onClick={back} disabled={pending}>
                  <ArrowLeft />
                  {text.back}
                </Button>
                <Button type="submit" variant="primary" disabled={pending}>
                  {pending ? text.saving : text.next}
                  <ArrowRight />
                </Button>
              </div>
            </form>
          )}
          {effectiveKind === "connection" && connection?.(back)}
        </section>
      </div>
    </CutFrame>
  );
}
