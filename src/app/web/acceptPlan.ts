import type { Directory, Member } from "@contract";
import { purposeAfterBrief, type Purpose } from "../../slices/shared/goals/ui/web";

type Accepted = Parameters<typeof purposeAfterBrief>[2] & { roles: readonly { id: string }[] };

/**
 * The records an approved plan writes (F54). The first officer's choice for a new role takes whole turns, so
 * everything written is built after them, from the crew and the board as they are then.
 */
export async function acceptedPlan<B extends Accepted>(
  brief: B,
  main: boolean,
  ports: {
    /** The crew of now with the plan's roles on it; throws when the plan no longer fits it. */
    staffed: () => Directory;
    purpose: () => Purpose;
    /** Absent where nothing is configured. */
    hire?: (team: Directory, person: Member, role: B["roles"][number]) => Promise<Member>;
    changed: string;
  },
) {
  const chosen: Member[] = [];
  if (ports.hire) {
    const team = ports.staffed();
    for (const role of brief.roles) {
      const person = team.members.find((m) => m.id === role.id)!;
      Object.assign(person, await ports.hire(team, person, role));
      chosen.push(person);
    }
  }
  const crew = ports.staffed();
  for (const { id, subscriptionId, name, avatar, model, effort, prompt } of chosen) {
    const person = crew.members.find((m) => m.id === id)!;
    // The model was chosen from this subscription and no other.
    if (person.subscriptionId !== subscriptionId) throw Error(ports.changed);
    Object.assign(person, { name, avatar, model, effort, prompt });
  }
  const purpose = ports.purpose();
  return { crew, purpose: purposeAfterBrief(purpose, purpose.tasks, brief, main) };
}
