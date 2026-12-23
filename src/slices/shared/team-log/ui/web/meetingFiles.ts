// Files of a meeting (F08, MEDIA delivery 3): the composer of a meeting keeps its files as drafts of the thread
// `meeting:<scope>`, and the captain's line goes with them as trailing marker lines, as a letter of the work chat does.

import { useState, useSyncExternalStore } from "react";
import { compose, type MediaFile, type MediaPorts } from "./attachments";
import { plain, sensitive } from "./meeting";
import { ChatStore } from "./workChatState";

/** The journal takes this many characters of one line, its files' markers included. */
const LINE_LIMIT = 1600;

/** The thread of a meeting's conversation: `meeting:project` or `meeting:task/<id>`. */
export const meetingKey = (scope: string) => "meeting:" + scope;

/** The composer's store for a meeting: files only with the host's ports and outside a pause. */
export function meetingStore(source: { media: () => MediaPorts | undefined; paused: () => boolean }) {
  return new ChatStore({ load: async () => [], send: async () => [], paused: source.paused, media: source.media });
}

/** The composer's files of a meeting, and the line `draft` makes with them. `source` is the room's live props. */
export function useMeetingFiles(
  scope: string,
  source: { current: { media?: MediaPorts; paused?: boolean } },
  draft: string,
) {
  const [files] = useState(() => meetingStore({ media: () => source.current.media, paused: () => !!source.current.paused }));
  useSyncExternalStore(files.subscribe, files.snapshot, files.snapshot);
  const thread = meetingKey(scope);
  return { files, thread, letter: meetingLetter(draft, files.ready(thread)) };
}

/** The text of the captain's line with its files, or nothing when it may not be sent (a secret, too long, empty). */
export function meetingLetter(draft: string, files: readonly MediaFile[]): string | undefined {
  const text = plain(draft);
  if (sensitive(text)) return undefined;
  const line = compose(text, files);
  return line && line.length <= LINE_LIMIT ? line : undefined;
}
