import { useRef, useState } from "react";
import { boardInstructions, decodeBoard, type Board } from "./display";
import { hasActivity, live, type Goal } from "./model";

type Proposal = { board: Board; scope: string };

export function useBoardProposal(goal: Goal, current: Board, actor: string) {
  const [pending, setPending] = useState<Proposal>();
  const scope = JSON.stringify([actor, goal.title, current]);
  const active = hasActivity(goal) && !!goal.title && !!actor;
  const latest = useRef(scope);
  latest.current = scope;
  const draft = active && scope === pending?.scope ? pending.board : undefined;
  const discard = () => setPending(undefined);

  async function discuss(send: (instructions: string) => Promise<string>, invalid: string) {
    if (!active) return send("");
    const context = {
      current,
      draft,
      availableFacts: (goal.facts ?? []).map(({ id, label, unit, target }) => ({ id, label, unit, target })),
      stages: goal.subgoals?.slice(0,12).map(s => s.title),
      activity: goal.tasks.filter(live).slice(0, 18).map(row => ({ title:row.title, status:row.status, result:!!row.output })),
    };
    const answer = await send(boardInstructions() + "\n" + JSON.stringify(context));
    if (!/^\s*(?:```(?:json)?\s*)?\{/iu.test(answer) || !/"board"\s*:/.test(answer)) return answer;
    try {
      const result = decodeBoard(answer);
      if (latest.current !== scope) return invalid;
      if (result.board.blocks.some(b => b.fact && !goal.facts?.some(f => f.id === b.fact))) return invalid;
      setPending({ board: result.board, scope });
      return result.answer;
    } catch { return invalid; }
  }
  return { discuss, discard, draft };
}
