import { useEffect, useRef, useState, type ReactNode, type FormEvent } from "react";
import { ArrowLeft, ArrowRight, X } from "lucide-react";
import { BrandMark, Button, Field, LanguageMenu, Notice } from "#controls";
import { useCopy, useLocale } from "#locale";
import { submitProfile, type Profile, type ProfileProblem } from "./model";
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
  shipDetails?: ReactNode;
  onClose?: () => void;
  // Оставлено для совместимости вызовов: второй фон больше не рисуется.
  background?: boolean;
};

function initialStepKind(initialStep: 1 | 2 | 3): StepKind {
  if (initialStep === 3) return "connection";
  if (initialStep === 2) return "profile";
  return "welcome";
}

export default function Introduction({
  profile,
  portrait,
  initialStep = 1,
  onProfile,
  connection,
  extraStep,
  shipDetails,
  onClose,
}: Props) {
  const [stepKind, setStepKind] = useState<StepKind>(() => initialStepKind(initialStep));
  const [data, edit] = useState(profile);
  const [pending, setPending] = useState(false);
  const [error, report] = useState<ProfileProblem>();
  const dialog = useRef<HTMLDialogElement>(null);
  const text = useCopy(introduction);
  const { language } = useLocale();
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
    if (pending) return;
    report(undefined);
    setPending(true);
    try {
      const { next, problem } = await submitProfile(data, onProfile);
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
    <dialog
      className={s.dialog}
      ref={dialog}
      aria-labelledby="setup-title"
      onCancel={(e) => {
        e.preventDefault();
        if (!pending) onClose?.();
      }}
    >
      <div className={s.panel}>
        <header>
          <div className={s.bar}>
            <span>{text.start}</span>
            <LanguageMenu />
            {onClose && (
              <button
                type="button"
                className={s.close}
                onClick={onClose}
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
              <span className={s.mark}>
                <BrandMark />
              </span>
            )}
            <div>
              <div className={s.kicker}>{effectiveKind === "welcome" ? text.officer : progress}</div>
              <h1 id="setup-title" tabIndex={-1}>
                {headingTitle}
              </h1>
            </div>
          </div>
          {effectiveKind === "welcome" && (
            <>
              <p className={s.greeting}>{text.greeting}</p>
              <Button
                autoFocus
                variant="primary"
                className={s.start}
                onClick={() => setStepKind(extraStep ? "extra" : "profile")}
              >
                {text.begin}
                <ArrowRight />
              </Button>
              <div className={s.counter}>{progress}</div>
            </>
          )}
          {effectiveKind === "extra" && extraStep?.render(back, () => setStepKind("profile"))}
          {effectiveKind === "profile" && (
            <form className={s.form} onSubmit={submit} noValidate>
              <Field
                label={text.name}
                name="name"
                required
                autoComplete="name"
                maxLength={64}
                value={data.name}
                onChange={(e) => {
                  report(undefined);
                  edit({ ...data, name: e.target.value });
                }}
                placeholder={text.nameHint}
              />
              <Field
                label={text.email}
                name="email"
                type="email"
                required
                autoComplete="email"
                maxLength={254}
                value={data.email}
                onChange={(e) => {
                  report(undefined);
                  edit({ ...data, email: e.target.value });
                }}
                placeholder="name@example.com"
              />
              <Field
                label={text.ship}
                name="ship"
                required
                autoComplete="off"
                maxLength={32}
                value={data.ship}
                onChange={(e) => {
                  report(undefined);
                  edit({ ...data, ship: e.target.value });
                }}
                placeholder={language === "ru" ? "Киль" : "Keel"}
              />
              {shipDetails}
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
    </dialog>
  );
}
