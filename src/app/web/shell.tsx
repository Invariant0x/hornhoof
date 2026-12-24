// The host without a world (P3, variant А): the home is the Tasks tab, the Bridge and the Shipyard are not
// offered, and no new screen appears: only the existing tabs are reachable from a plain row of buttons.
// Whether a world is installed is read from what the server lists, never from a name in the code.
import { useEffect, useState } from "react";
import { api } from "#api";

type Listed = { id: string };

/** A world is installed when the server lists a slice of a world (`directions/<world>/<slice>`). */
export function hasWorld(features: readonly Listed[]): boolean {
  return features.some((feature) => typeof feature.id === "string" && feature.id.startsWith("directions/"));
}

/**
 * Whether the server lists a world. Any answer that is not a list (an object, no body, a body that is not JSON,
 * a refusal or a network failure) means: no world. The world is never assumed and the answer never stays unknown.
 */
export async function readWorld(): Promise<boolean> {
  try {
    const list = await api<unknown>("/api/features");
    return Array.isArray(list) && hasWorld(list as Listed[]);
  } catch {
    return false;
  }
}

/** `undefined` only while the list is on its way, then true or false. */
export function useWorldPresent(): boolean | undefined {
  const [present, setPresent] = useState<boolean | undefined>(undefined);
  useEffect(() => {
    let alive = true;
    void readWorld().then((world) => alive && setPresent(world));
    return () => {
      alive = false;
    };
  }, []);
  return present;
}

type Page = "tasks" | "chat" | "crew" | "settings";

export function WorldlessNav({
  page,
  go,
  labels,
  className,
  unread = 0,
}: {
  page: string | undefined;
  go: (page: Page) => void;
  labels: Record<Page, string>;
  className?: string;
  /** READ: the one summary's unread lines, shown on the Communications tab. */
  unread?: number;
}) {
  const pages: Page[] = ["tasks", "chat", "crew", "settings"];
  return (
    <nav className={className} aria-label={labels.tasks}>
      {pages.map((id) => (
        <button key={id} type="button" aria-current={page === id ? "page" : undefined} onClick={() => go(id)}>
          {labels[id]}
          {id === "chat" && unread > 0 && <span data-unread="">{` · ${unread}`}</span>}
        </button>
      ))}
    </nav>
  );
}
