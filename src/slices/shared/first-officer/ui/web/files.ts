import { marker, split } from "../../../team-log/ui/web";

/**
 * F08 officer media: an officer turn whose captain's text ends in file lines. The text goes as the mission's raw (the
 * goal and its records keep it), the trailing file lines go as the letter's ready-made lines.
 */
export function withFiles<Send>(reply: (raw: string, send: Send, profile: string, files: readonly string[]) => Promise<string>) {
  return (raw: string, send: Send, profile: string) => {
    const { text, files } = split(raw);
    return reply(text, send, profile, files.map(marker));
  };
}
