import type { Session } from "@contract";

/**
 * The owner of a first-run setup. A retry of the confirmation (a lost answer, a second press) finds the
 * owner already held and registers nobody again; only a changed name or email is sent as a profile edit.
 */
export async function ownerFor<O extends { session: Session; hydrate(): Promise<unknown> }>(
  held: { current?: O },
  profile: { name: string; email: string },
  ports: { register(): Promise<O>; rename(): Promise<Session> },
): Promise<O> {
  const owner = held.current ?? (await ports.register());
  held.current = owner;
  await owner.hydrate();
  if (owner.session.user?.email !== profile.email.toLowerCase() || owner.session.user.name !== profile.name)
    owner.session = await ports.rename();
  return owner;
}
