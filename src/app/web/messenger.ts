/** A thread of the messenger (WorkChat's ThreadKey): a direct dialog with one member or a department group. */
type Thread = Readonly<{ kind: "direct" | "group"; id: string }>;

/**
 * U3/F08 MEDIA: where the chat may offer files. Every direct dialog carries them, the officer's too (the main install
 * has only the captain and the officer), and so does a department group: the server asks departments who is in it.
 */
export function filesIn(key: Thread) {
  return key.kind === "direct" || key.kind === "group";
}

/**
 * U3 + U1: an opened dialog is the thread of the address (a direct one closes the group); Back (no dialog) closes both,
 * and the address is the centre itself.
 */
export function dialogTo(select: (id: string | undefined) => void, openGroup: (id: string | undefined) => void) {
  return (key: Thread | undefined) => {
    if (key?.kind !== "group") select(key?.id);
    openGroup(key?.kind === "group" ? key.id : undefined);
  };
}
