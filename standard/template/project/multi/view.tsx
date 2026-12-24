import { useState } from "react";
import { placeObject, type Placed } from "../../logic/place";

export default function View() {
  const [objects, setObjects] = useState<Placed[]>([]);
  return (
    <main>
      <h1>Поле</h1>
      <button onClick={() => setObjects(placeObject(objects, { id: `o${objects.length + 1}`, x: objects.length, y: 0 }))}>Поставить</button>
      <ul>{objects.map((object) => <li key={object.id}>{object.id}: {object.x}, {object.y}</li>)}</ul>
    </main>
  );
}
