import { useState } from "react";
import { FileText } from "lucide-react";
import { ToolRow, Field } from "#controls";
import { useCopy } from "#locale";
import type { Member } from "@contract";
import { profileCopy } from "./profileCopy";
import { HeldList, InstructionBase } from "./InstructionBase";
import s from "./profile.module.css";

/**
 * The agent's work instructions: the last row of its card, the same row as the host's Schedule and Inbox. All of the
 * agent's work is here and only here: the general instruction, then its profiles and skills in one base. Everything
 * edits the card's draft (saved with the card), so folding the row only unmounts the editor. A removed or paused
 * agent's instructions are read only.
 */
export function Persona({
  member,
  patch,
  readOnly,
  locked = false,
  initiallyOpen = false,
  rulesOpen = false,
  officerId,
}: {
  member: Member;
  patch: (next: Partial<Member>) => void;
  readOnly: boolean;
  locked?: boolean;
  initiallyOpen?: boolean;
  /** The specific rules' own row, folded by default. */
  rulesOpen?: boolean;
  officerId?: string;
}) {
  const text = useCopy(profileCopy);
  const [open, show] = useState(initiallyOpen);
  return (
    <ToolRow title={text.advanced} icon={<FileText aria-hidden />} open={open} onToggle={() => show(!open)}>
      {readOnly || locked ? (
        <div className={s.persona}>
          <p className={s.preview}>{member.prompt || text.noPrompt}</p>
          <HeldList member={member} officerId={officerId} />
        </div>
      ) : (
        <div className={s.persona}>
          <Field
            multiline
            label={text.prompt}
            value={member.prompt ?? ""}
            rows={3}
            maxLength={8000}
            placeholder={text.promptHint}
            onChange={(e) => patch({ prompt: e.target.value })}
          />
          <InstructionBase member={member} patch={patch} rulesOpen={rulesOpen} officerId={officerId} />
        </div>
      )}
    </ToolRow>
  );
}
