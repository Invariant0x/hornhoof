import type { Directory, FurnitureLayout, Session, Subgoal, WorkItem } from "@contract";
import type { Purpose } from "../../slices/goals/ui/web";
import { ProjectClient, type ProjectWiring } from "../../platform/web/project";
import type { Ship } from "./world";

export type Records = {
  "workspace/crew": Directory;
  "workspace/goals": Omit<Purpose, "tasks" | "subgoals"> & {
    name: string;
    onboarded?: boolean;
    confirmed?: boolean;
  };
  "workspace/assignments": { scope: string; items: WorkItem[]; subgoals?: Subgoal[] };
  "worlds/ship/shipyard": Ship;
  "worlds/ship/decor": FurnitureLayout;
};
export type Slice = keyof Records;

/** How the platform client reaches this ship's records: the composition table of the project. */
export const wiring: ProjectWiring<Records> = {
  project: "/api/project",
  people: "/api/workspace/membership",
  crew: "workspace/crew",
  participantMay: ["workspace/assignments"],
  state: (key) => "/api/" + key + "/state",
  keepalive: (key) => key === "worlds/ship/shipyard",
};

/** The addresses whose writes wait out a full disk and are retried: the project, every record's state, the mailbox sends, and workspace department/tool mutations. */
export const storageWrites =
  /^\/api\/(project|workspace\/[\w-]+\/state|worlds\/ship\/[\w-]+\/state|workspace\/inbox\/[^?#]+|workspace\/departments(?:\/[^?#]+)?|workspace\/project-tools(?:\/[^?#]+)?)$/;

/** The project of this ship: the platform's document client over the ship's records. */
export class Project extends ProjectClient<Records> {
  constructor(session: Session, expired: () => void) {
    super(session, expired, wiring);
  }
  assignments(next: Pick<Purpose, "subgoals" | "tasks">): Records["workspace/assignments"] {
    return {
      scope: this.read("workspace/assignments")?.scope ?? "initial",
      items: next.tasks,
      subgoals: next.subgoals ?? [],
    };
  }
  // The only place that names the ship's records: the rest of the host reads and writes through these.
  crew() {
    return this.read("workspace/crew");
  }
  goal() {
    return this.read("workspace/goals");
  }
  work() {
    return this.read("workspace/assignments");
  }
  shipyard() {
    return this.read("worlds/ship/shipyard");
  }
  decor() {
    return this.read("worlds/ship/decor");
  }
  putCrew(value: Records["workspace/crew"]) {
    return this.put("workspace/crew", value);
  }
  putGoal(value: Records["workspace/goals"]) {
    return this.put("workspace/goals", value);
  }
  putWork(value: Records["workspace/assignments"]) {
    return this.put("workspace/assignments", value);
  }
  putShipyard(value: Records["worlds/ship/shipyard"]) {
    return this.put("worlds/ship/shipyard", value);
  }
  putDecor(value: Records["worlds/ship/decor"]) {
    return this.put("worlds/ship/decor", value);
  }
  /** Writes the first records of a project in one transaction. */
  start(records: {
    crew?: Records["workspace/crew"];
    goal?: Records["workspace/goals"];
    work?: Records["workspace/assignments"];
  }) {
    return this.initialize({
      ...(records.crew ? { "workspace/crew": records.crew } : {}),
      ...(records.goal ? { "workspace/goals": records.goal } : {}),
      ...(records.work ? { "workspace/assignments": records.work } : {}),
    });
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
          crew: keys.has("workspace/crew"),
          goals: keys.has("workspace/goals"),
          assignments: keys.has("workspace/assignments"),
          shipyard: keys.has("worlds/ship/shipyard"),
          decor: keys.has("worlds/ship/decor"),
        },
        message,
      ),
    );
  }
}
