import { useState } from "react";
import type { Note } from "../../contract/note";
import { addNote } from "../../logic/notes";

export default function View() {
  const [notes, setNotes] = useState<Note[]>([]);
  const [text, setText] = useState("");
  return (
    <main>
      <h1>Notes</h1>
      <input value={text} onChange={(event) => setText(event.target.value)} />
      <button onClick={() => { setNotes(addNote(notes, text)); setText(""); }}>Add</button>
      <ul>{notes.map((note) => <li key={note.id}>{note.text}</li>)}</ul>
    </main>
  );
}
