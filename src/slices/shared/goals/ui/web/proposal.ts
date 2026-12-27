import { useRef, useState } from "react";
import { boardInstructions, boardText, decodeBoard, type Board } from "./display";
import { hasActivity, live, type Goal } from "./model";

/** The words of a reply that proposes a board, for the live answer and for the history, which keeps the reply as it came. */
export function boardReply(raw: string, invalid: string): { text: string; board?: Board } {
  if (!/^\s*(?:```(?:json)?\s*)?\{/iu.test(raw) || !/"board"\s*:/.test(raw)) return { text: raw };
  try {
    const { answer, board } = decodeBoard(raw);
    return { text: answer, board };
  } catch {
    return { text: invalid };
  }
}

type Proposal = { board: Board; scope: string };

export function useBoardProposal(goal: Goal, current: Board, actor: string) {
  const [pending, setPending] = useState<Proposal>();
  const scope = JSON.stringify([actor, goal.title, boardText(current)]);
  const active = hasActivity(goal) && !!actor;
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
    const { text, board } = boardReply(await send(boardInstructions() + "\n" + JSON.stringify(context)), invalid);
    if (!board) return text;
    if (latest.current !== scope) return invalid;
    if (board.blocks.some(b => b.fact && !goal.facts?.some(f => f.id === b.fact))) return invalid;
    setPending({ board, scope });
    return text;
  }
  return { discuss, discard, draft };
}
