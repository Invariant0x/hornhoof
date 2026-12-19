import { useEffect, useMemo, useRef, useState } from "react";
import type { Directory } from "@contract";
import { getWatch } from "./client";
import { nextPatrolEvent, type PatrolEvent } from "./patrol";

export const OPS_WATCH_SKILL_ID = "ops-task-watch";
const PATROL_POLL_MS = 30_000;

export type { PatrolEvent };

/** What the patrol needs to know about the crew: the host supplies it from the crew slice. */
export type PatrolCrew = {
  skillIds: (member: Directory["members"][number]) => readonly string[];
  activeAccount: (directory: Directory, member: Directory["members"][number]) => unknown;
};

export function eligibleWatchStaff(
  directory: Directory,
  dismissed: readonly string[],
  crew: PatrolCrew,
): string[] {
  return directory.members
    .filter(
      (member) =>
        member.kind === "agent" &&
        !dismissed.includes(member.id) &&
        crew.skillIds(member).includes(OPS_WATCH_SKILL_ID) &&
        Boolean(crew.activeAccount(directory, member)),
    )
    .map((member) => member.id);
}

export function usePatrol({
  enabled,
  paused,
  directory,
  dismissed,
  crew,
}: {
  enabled: boolean;
  paused: boolean;
  directory: Directory;
  dismissed: readonly string[];
  crew: PatrolCrew;
}): PatrolEvent | undefined {
  const [patrol, setPatrol] = useState<PatrolEvent>();
  const seenRef = useRef(new Map<string, number>());

  const eligibleKey = useMemo(
    () => eligibleWatchStaff(directory, dismissed, crew).join(","),
    [directory, dismissed, crew],
  );

  useEffect(() => {
    if (!enabled || paused || !eligibleKey) return;
    const eligible = new Set(eligibleKey.split(","));
    const controller = new AbortController();

    const poll = async () => {
      if (controller.signal.aborted || document.hidden) return;
      try {
        const watch = await getWatch(controller.signal);
        if (controller.signal.aborted) return;
        const event = nextPatrolEvent(watch, eligible, seenRef.current, Date.now());
        if (event) {
          setPatrol((prev) => (prev?.id === event.id && prev.at === event.at ? prev : event));
        }
      } catch {
        /* Low-frequency patrol observation never disrupts the bridge on transient errors. */
      }
    };

    void poll();
    const timer = window.setInterval(() => {
      void poll();
    }, PATROL_POLL_MS);

    return () => {
      controller.abort();
      window.clearInterval(timer);
    };
  }, [enabled, paused, eligibleKey]);

  return patrol;
}

/** Whether the member's skills include the task-watch duty. */
export const watchesOps = (skills: readonly string[]) => skills.includes(OPS_WATCH_SKILL_ID);
