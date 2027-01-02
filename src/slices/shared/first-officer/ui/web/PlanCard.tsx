import { useCopy } from "#locale";
import { decodePlan, type Plan } from "./decode";
import { mission } from "./missionCopy";
import s from "./plan.module.css";

function read(block: string): Plan | undefined {
  try {
    return decodePlan(block);
  } catch {
    // A plan that does not fit the form draws no card; the officer's words stay in the chat.
    return;
  }
}

/** The plan the officer showed, to be read: what changes it or starts it is said in the chat. */
export function PlanCard({ block }: { block: string }) {
  const words = useCopy(mission);
  const plan = read(block);
  if (!plan) return null;
  return (
    <div className={s.plan}>
      <div>
        <h2>{plan.title}</h2>
        <p>{plan.result}</p>
      </div>
      {plan.branches.map((branch, at) => (
        <section key={at}>
          <h3>
            <span>{String(at + 1).padStart(2, "0")}</span>
            {branch.title}
          </h3>
          <p>{branch.reason}</p>
          <ul>
            {branch.tasks.map((task, index) => (
              <li key={index}>
                {task.title}
                <small>{task.role.toLowerCase() === "captain" ? words.captain : task.role}</small>
                <p>{task.detail}</p>
                {task.criteria && (
                  <p>
                    <b>{words.criteria}:</b> {task.criteria}
                  </p>
                )}
              </li>
            ))}
          </ul>
        </section>
      ))}
      {plan.departments.map((department) => (
        <p key={department.name}>
          <b>{words.department}:</b> {department.name}
          {department.purpose ? ` · ${department.purpose}` : ""}
        </p>
      ))}
    </div>
  );
}
