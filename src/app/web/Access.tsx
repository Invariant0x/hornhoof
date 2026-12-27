import { useEffect, useRef, useState, type ReactNode } from "react";
import type { Session } from "@contract";
import { ApiError } from "#api";
import Membership, { LeaveWindow, currentSession, inviteToken, loginTicket, mayLeave, ownerFor, redeemLogin, registerOwner, signOut, updateProfile } from "../../slices/shared/membership/ui/web";
import { Intro, type Profile } from "../../slices/shared/welcome/ui/web";
import {
  extractErrorCode,
  pinDraft,
  writePendingHullDraft,
  type PendingHullDraft,
  HullCatalogError,
  useOnboardingHulls,
} from "./world";
import { HullPinGate } from "./lazyWorld";
import { useWorldPresent } from "./shell";
import { useCopy } from "#locale";
import { Loading } from "#controls";
import { Project } from "./project";
import { initialTeam, mergePeople } from "../../slices/shared/crew/ui/web";
import { initialGoal } from "../../slices/shared/goals/ui/web";
import ui from "./access.module.css";

const copy = {
  en: {
    load: "Opening your ship…",
    failed: "Couldn’t reach the project.",
    invalid: "This sign-in link is invalid or has expired. Request a new link.",
    leave: "Couldn’t sign out.",
  },
  ru: {
    load: "Открываем корабль…",
    failed: "Нет связи с проектом.",
    invalid: "Ссылка недействительна или истекла. Запросите новую ссылку.",
    leave: "Не удалось выйти.",
  },
  "pt-BR": {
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
  const [error, fail] = useState<"failed" | "invalid" | Error>();
  const [retry, refresh] = useState(0);
  const text = useCopy(copy);
  const [asked, ask] = useState<"asked" | "leaving" | "refused">();

  const [token, setToken] = useState(() => inviteToken(location.hash));
  const ticket = useRef(loginTicket(location.hash));
  const signup = useRef<Project>(undefined);
  const changesEmail = useRef(location.hash.startsWith("#email="));
  // The offline Bridge (stack/bridge) is opened as a file; the dev server no longer serves its page.
  const localFile = location.protocol === "file:";
  const world = useWorldPresent();
  const onboardingHulls = useOnboardingHulls(
    world === true && !localFile && !pinRecovery && Boolean(session?.setup && !session.external && !token),
  );
  useEffect(() => {
    if (localFile) return;
    let disposed = false;
    const controller = new AbortController();
    const signal = controller.signal;
    const timer = window.setTimeout(() => controller.abort(), 18000);
    const code = ticket.current;
    if (code || token) {
      history.replaceState(history.state, "", location.pathname + location.search);
      ticket.current = undefined;
    }
    let why: "failed" | "invalid" | Error = "failed";
    // A ticket the server did not judge (a lost line, a 5xx, too many attempts) goes again with "Try again".
    const redeem = (ticketCode: string) =>
      redeemLogin(ticketCode, signal).catch((refusal: unknown) => {
        const status = refusal instanceof ApiError ? refusal.status : undefined;
        // Somebody is signed in already and the link is not needed, unless it was to change their address.
        const signedIn = (refusal as ApiError).code === "signed_in";
        if (signedIn && !changesEmail.current) return currentSession(signal);
        // A taken address is refused in the server's own words.
        why = status === 403 || signedIn ? "invalid" : status === 409 ? (refusal as ApiError) : "failed";
        if (!disposed && (status === undefined || status >= 500 || status === 429)) ticket.current = ticketCode;
        throw refusal;
      });
    const start = async () => {
      const value = session ?? (code ? await redeem(code) : await currentSession(signal, !!token));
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
      if (!disposed) fail(why);
    }).finally(() => clearTimeout(timer));
    return () => {
      disposed = true;
      clearTimeout(timer);
      controller.abort();
    };
  }, [session, token, retry, localFile]);
  useEffect(() => {
    // A link pasted into the open page changes only the fragment: the page starts anew to take it.
    const pasted = () => {
      if (loginTicket(location.hash) || inviteToken(location.hash)) location.reload();
    };
    addEventListener("hashchange", pasted);
    return () => removeEventListener("hashchange", pasted);
  }, []);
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
      if (world !== false) await onboardingHulls.pinSelectedHull(ship);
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
    if (next.user && token) setToken(undefined);
    update(next);
  }
  async function leave() {
    try {
      await project?.idle();
      await signOut();
      project?.stop();
      location.replace(location.pathname + location.search);
    } catch {
      ask("refused");
    }
  }
  if (error)
    return (
      <div className={ui.wait}>
        <Loading
          text={text.load}
          error={error instanceof Error ? error.message : text[error]}
          onRetry={() => {
            fail(undefined);
            refresh((n) => n + 1);
          }}
        />
      </div>
    );
  if (project) {
    const { user, external } = project.session;
    const here = project.owner && !external;
    return (
      <>
        {children(project, mayLeave(project.session) ? () => ask("asked") : undefined)}
        {asked && (
          <LeaveWindow
            email={user!.email}
            here={here}
            busy={asked === "leaving"}
            refusal={asked === "refused" ? text.leave : undefined}
            onCancel={() => ask(undefined)}
            onConfirm={() => {
              ask("leaving");
              void leave();
            }}
          />
        )}
      </>
    );
  }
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
    // A server without a world has no hulls: the first owner is registered without the hull step.
    if (world === false) {
      return <Intro profile={{ name: "", email: "", ship: "" }} onProfile={create} />;
    }
    if (world === undefined) {
      return (
        <div className={ui.wait} role="status">
          {text.load}
        </div>
      );
    }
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
        profile={{ name: "", email: "", ship: "" }}
        extraStep={onboardingHulls.extraStep}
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
