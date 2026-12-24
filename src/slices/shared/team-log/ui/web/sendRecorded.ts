import type { VoiceRecorder } from "./voice";

/** Sends the recording, one send at a time. It is thrown away only after the send worked, so a refusal keeps it for
    another try or for discarding; the caller shows why it was refused. */
export async function sendRecorded(
  voice: Pick<VoiceRecorder, "state" | "discard">,
  onSend: (file: File) => Promise<void>,
  sending: { current: boolean },
): Promise<boolean> {
  const state = voice.state();
  if (sending.current || state.kind !== "recorded") return false;
  sending.current = true;
  try {
    await onSend(state.file);
  } catch {
    return false;
  } finally {
    sending.current = false;
  }
  voice.discard();
  return true;
}
