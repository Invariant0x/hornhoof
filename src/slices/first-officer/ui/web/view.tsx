import { useCopy } from "#locale";
import { Notice } from "#controls";
import { mission } from "./missionCopy";

// Planning lives in the first officer’s existing chat. The generic slice browser only
// explains how to reach that flow and never starts another conversation.
export default function View() {
  const words = useCopy(mission);
  return <Notice>{words.chatOnly}</Notice>;
}
