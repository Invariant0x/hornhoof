import { useRef, useState } from "react";
import { answerObjects, commandOf } from "#api";
import { boardInstructions, boardText, decodeBoard, type Board } from "./display";
import { hasActivity, live, type Goal } from "./model";

const proposesBoard = (value: Record<string, unknown>) => value.action === "board" || ("answer" in value && "board" in value);

/** `said` after what the reply holds besides its board: another command is not lost with it. */
const beside = (raw: string, said: string) => [commandOf(raw, proposesBoard)?.words, said].filter(Boolean).join("\n\n");

/** The words of a reply that proposes a board, for the live answer and for the history, which keeps the reply as it
    came. One from before the command has no `action`: it is the object with both an `answer` and a `board`. Another
    command of the same reply stays in the words for the one who reads it. */
export function boardReply(raw: string, invalid: string): { text: string; board?: Board } {
  const found = answerObjects(raw).find(({ text, value }) => (value ? proposesBoard(value) : /"action"\s*:\s*"board"/.test(text)));
  if (!found) return { text: raw };
  const proposed = decodeBoard(found.value);
  if (!proposed) return { text: beside(raw, invalid) };
  return { text: beside(raw, proposed.answer), board: proposed.board };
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
      stages: goal.subgoals?.slice(0,12).map(s => s.title),
      activity: goal.tasks.filter(live).slice(0, 18).map(row => ({ title:row.title, status:row.status, result:!!row.output })),
    };
    const reply = await send(boardInstructions() + "\n" + JSON.stringify(context));
    const { text, board } = boardReply(reply, invalid);
    if (!board) return text;
    if (latest.current !== scope) return beside(reply, invalid);
    setPending({ board, scope });
    return text;
  }
  return { discuss, discard, draft };
}
