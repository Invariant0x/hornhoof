import type { Directory, FurnitureLayout, Session, Subgoal, WorkItem } from "@contract";
import type { Purpose } from "../../slices/shared/goals/ui/web";
import { ProjectClient, type ProjectWiring } from "../../platform/web/project";
import type { Ship } from "./world";

export type Records = {
  "shared/crew": Directory;
  "shared/goals": Omit<Purpose, "tasks" | "subgoals" | "past"> & {
    name: string;
    onboarded?: boolean;
    confirmed?: boolean;
  };
  "shared/assignments": { scope: string; items: WorkItem[]; subgoals?: Subgoal[]; past?: Record<string, number> };
  "directions/ship/shipyard": Ship;
  "directions/ship/decor": FurnitureLayout;
};

/** How the platform client reaches this ship's records: the composition table of the project. */
export const wiring: ProjectWiring<Records> = {
  project: "/api/project",
  people: "/api/shared/membership",
  crew: "shared/crew",
  participantMay: ["shared/assignments", "shared/crew"],
  // What an invited person saves of the crew goes by its own address: only their own part of it is taken.
  state: (key, owner) => "/api/" + key + (key === "shared/crew" && !owner ? "/own" : "/state"),
  keepalive: (key) => key === "directions/ship/shipyard",
};

/** The addresses whose writes wait out a full disk and are retried: the project, every record's state, the mailbox sends, the creation of a department and tool mutations. */
export const storageWrites =
  /^\/api\/(project|shared\/[\w-]+\/state|shared\/crew\/own|directions\/ship\/[\w-]+\/state|shared\/inbox\/[^?#]+|shared\/departments|shared\/project-tools(?:\/[^?#]+)?)$/;

/** The project of this ship: the platform's document client over the ship's records. */
export class Project extends ProjectClient<Records> {
  constructor(session: Session, expired: () => void) {
    super(session, expired, wiring);
  }
  assignments(next: Pick<Purpose, "subgoals" | "tasks">): Records["shared/assignments"] {
    return {
      scope: this.read("shared/assignments")?.scope ?? "initial",
      items: next.tasks,
      subgoals: next.subgoals ?? [],
    };
  }
  // The only place that names the ship's records: the rest of the host reads and writes through these.
  crew() {
    return this.read("shared/crew");
  }
  goal() {
    return this.read("shared/goals");
  }
  work() {
    return this.read("shared/assignments");
  }
  shipyard() {
    return this.read("directions/ship/shipyard");
  }
  decor() {
    return this.read("directions/ship/decor");
  }
  putCrew(value: Records["shared/crew"]) {
    return this.put("shared/crew", value);
  }
  putGoal(value: Records["shared/goals"]) {
    return this.put("shared/goals", value);
  }
  putWork(value: Records["shared/assignments"]) {
    return this.put("shared/assignments", value);
  }
  putShipyard(value: Records["directions/ship/shipyard"]) {
    return this.put("directions/ship/shipyard", value);
  }
  putDecor(value: Records["directions/ship/decor"]) {
    return this.put("directions/ship/decor", value);
  }
  /** Writes the first records of a project in one transaction. `quiet`: as for `put`, a refusal is the caller's alone. */
  start(records: {
    crew?: Records["shared/crew"];
    goal?: Records["shared/goals"];
    work?: Records["shared/assignments"];
  }, quiet?: boolean) {
    return this.initialize({
      ...(records.crew ? { "shared/crew": records.crew } : {}),
      ...(records.goal ? { "shared/goals": records.goal } : {}),
      ...(records.work ? { "shared/assignments": records.work } : {}),
    }, quiet);
  }
  /** Calls back with which of the ship's records changed on the server. */
  watch(
    callback: (
      changed: { crew: boolean; goals: boolean; assignments: boolean; shipyard: boolean; decor: boolean },
      message?: string,
    ) => void,
  ) {
    return this.listen((keys, message) =>
      callback(
        {
          crew: keys.has("shared/crew"),
          goals: keys.has("shared/goals"),
          assignments: keys.has("shared/assignments"),
          shipyard: keys.has("directions/ship/shipyard"),
          decor: keys.has("directions/ship/decor"),
        },
        message,
      ),
    );
  }
}
