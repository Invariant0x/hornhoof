import { useEffect, useRef, useState, type ReactNode } from "react";
import type { Session } from "@contract";
import Membership, { currentSession, inviteToken, loginTicket, ownerFor, redeemLogin, registerOwner, signOut, updateProfile } from "../../slices/membership/ui/web";
import { Intro, type Profile, defaultShip } from "../../slices/welcome/ui/web";
import {
  extractErrorCode,
  pinDraft,
  writePendingHullDraft,
  type PendingHullDraft,
  HullCatalogError,
  HullPinGate,
  useOnboardingHulls,
} from "./world";
import { useCopy, useLocale } from "#locale";
import { Button, Notice } from "#controls";
import { Project } from "./project";
import { initialTeam, mergePeople } from "../../slices/crew/ui/web";
import { initialGoal } from "../../slices/goals/ui/web";
import ui from "./access.module.css";

const copy = {
  en: {
    retry: "Try again",
    load: "Opening your ship…",
    failed: "Couldn’t reach the project.",
    invalid: "This sign-in link is invalid or has expired. Request a new link.",
    leave: "Couldn’t sign out.",
  },
  ru: {
    retry: "Повторить",
    load: "Открываем корабль…",
    failed: "Нет связи с проектом.",
    invalid: "Ссылка недействительна или истекла. Запросите новую ссылку.",
    leave: "Не удалось выйти.",
  },
  "pt-BR": {
    retry: "Tentar de novo",
    load: "Abrindo sua nave…",
    failed: "Não foi possível acessar o projeto.",
    invalid: "Este link é inválido ou expirou. Solicite outro.",
    leave: "Não foi possível sair.",
  },
};

type PendingPinRecovery = {
  owner: Project;
  ship: string;
  draft: PendingHullDraft;
  errorCode?: string;
};

export function Access({ children }: { children: (project?: Project, logout?: () => void) => ReactNode }) {
  const [session, update] = useState<Session>();
  const [project, setProject] = useState<Project>();
  const [pinRecovery, setPinRecovery] = useState<PendingPinRecovery>();
  const [error, fail] = useState<"failed" | "invalid" | "leave">();
  const [retry, refresh] = useState(0);
  const { language } = useLocale();
  const text = useCopy(copy);

  const [token, setToken] = useState(() => inviteToken(location.hash));
  const ticket = useRef(loginTicket(location.hash));
  const signup = useRef<Project>(undefined);
  // The offline Bridge (stack/bridge) is opened as a file; the dev server no longer serves its page.
  const localFile = location.protocol === "file:";
  const onboardingHulls = useOnboardingHulls(
    !localFile && !pinRecovery && Boolean(session?.setup && !session.external && !token),
  );
  useEffect(() => {
    if (localFile) return;
    let disposed = false;
    const controller = new AbortController();
    const signal = controller.signal;
    const timer = window.setTimeout(() => controller.abort(), 18000);
    const code = ticket.current;
    if (code) {
      history.replaceState(null, "", location.pathname + location.search);
      ticket.current = undefined;
    }
    const start = async () => {
      const value =
        session ?? (code ? await redeemLogin(code, signal) : await currentSession(signal));
      if (disposed) return;
      if (!value.user || token) {
        if (!session) update(value);
        return;
      }
      const connected = new Project(value, () => location.reload());
      await connected.hydrate(signal);
      if (!disposed) setProject(connected);
    };
    start().catch(() => {
      if (!disposed) fail(code && !signal.aborted ? "invalid" : "failed");
    }).finally(() => clearTimeout(timer));
    return () => {
      disposed = true;
      clearTimeout(timer);
      controller.abort();
    };
  }, [session, token, retry, localFile]);
  if (localFile) return children();

  async function ensureProject(owner: Project, ship: string) {
    await owner.hydrate();
    if (!owner.goal()) {
      const crew = mergePeople(initialTeam(), owner.session);
      await owner.start({
        crew,
        goal: initialGoal(ship),
        work: owner.assignments({ tasks: [] }),
      });
    }
  }

  async function create({ name, email, ship }: Profile) {
    // Registration and hull pinning have separate revision domains. Reuse signup.current
    // so retries never create a second owner, and pin the hull BEFORE finishing project setup.
    const owner = await ownerFor(signup, { name, email }, {
      register: async () => new Project(await registerOwner({ name, email }), () => location.reload()),
      rename: () => updateProfile({ name, email }),
    });
    try {
      await onboardingHulls.pinSelectedHull(ship);
      await ensureProject(owner, ship);
      writePendingHullDraft(null);
    } catch (pinError) {
      const selected = onboardingHulls.selectedHull;
      if (selected) {
        setPinRecovery({
          owner,
          ship,
          draft: pinDraft(selected, ship),
          errorCode: extractErrorCode(pinError),
        });
        return;
      }
      throw pinError;
    }
    setProject(owner);
  }
  function accept(next: Session) {
    if (next.user && token) {
      history.replaceState(null, "", location.pathname + location.search);
      setToken(undefined);
    }
    update(next);
  }
  async function leave() {
    try {
      await project?.idle();
      await signOut();
      project?.stop();
      location.replace(location.pathname + location.search);
    } catch {
      fail("leave");
    }
  }
  if (error)
    return (
      <div className={ui.wait}>
        <Notice error>{text[error]}</Notice>
        <Button
          onClick={() => {
            fail(undefined);
            refresh((n) => n + 1);
          }}
        >
          {text.retry}
        </Button>
      </div>
    );
  if (project) return children(project, leave);
  if (pinRecovery) {
    return (
      <HullPinGate
        enabled
        owner
        finalizeRequired
        initialPending={pinRecovery.draft}
        initialErrorCode={pinRecovery.errorCode}
        onPinned={async (_state, shipName) => {
          await ensureProject(pinRecovery.owner, shipName || pinRecovery.ship);
          writePendingHullDraft(null);
          setPinRecovery(undefined);
          setProject(pinRecovery.owner);
        }}
      />
    );
  }
  if (session?.setup && !session.external && !token) {
    if (onboardingHulls.status === "error") {
      return <HullCatalogError error={onboardingHulls.error} onRetry={onboardingHulls.retry} />;
    }
    if (onboardingHulls.status !== "ready") {
      return (
        <div className={ui.wait} role="status">
          {onboardingHulls.loadingText}
        </div>
      );
    }
    return (
      <Intro
        profile={{ name: "", email: "", ship: defaultShip(language) }}
        extraStep={onboardingHulls.extraStep}
        shipDetails={onboardingHulls.shipDetails}
        onProfile={create}
      />
    );
  }
  if (session && (!session.user || token))
    return <Membership session={session} token={token} onSession={accept} />;
  return (
    <div className={ui.wait} role="status">
      {text.load}
    </div>
  );
}
