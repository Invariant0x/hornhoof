import type { Note } from "../contract/note";

/** Adds a note to the list; a blank text changes nothing. */
export function addNote(notes: Note[], text: string): Note[] {
  const clean = text.trim();
  return clean ? [...notes, { id: `n${notes.length + 1}`, text: clean }] : notes;
}
