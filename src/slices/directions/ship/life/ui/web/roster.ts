import { roles, type Role } from "./rhythm";

export type Booking = { id: string; role: Role; slot: number };

// The model is an appearance template. Work, reservations and selection
// always belong to the id of the person who is actually aboard.
export class Roster {
  private last?: Set<string>;
  private booked: Booking[] = [];
  private invited?: readonly string[];
  private beforeMeeting?: Booking[];
  private removed = new Set<string>();
  waiting: string[] = [];
  constructor(
    private capacity: number,
    previous?: Roster,
  ) {
    if (previous) {
      this.booked = previous.beforeMeeting ?? previous.booked;
      this.removed = new Set(previous.removed);
    }
  }
  remove(id: string) {
    this.removed.add(id);
    this.last = undefined;
  }
  recruit(id: string) {
    this.last = undefined;
    return this.removed.delete(id);
  }
  update(requested: ReadonlySet<string>, invited?: readonly string[]) {
    if (this.invited === invited && this.last?.size === requested.size) {
      let unchanged = true;
      for (const id of requested)
        if (!this.last.has(id)) {
          unchanged = false;
          break;
        }
      if (unchanged) return;
    }
    this.last = new Set(requested);
    this.invited = invited;
    const roster = new Set([...requested].filter((id) => id.length && !this.removed.has(id)));
    // A conference can temporarily borrow the visible slots of non-guests.
    // Admission still comes exclusively from the host's current directory.
    let outside: string[] = [];
    if (invited?.length && roster.size > this.capacity) {
      this.beforeMeeting ??= this.booked;
      const order = new Set([...invited, ...this.booked.map((b) => b.id), ...roster]);
      outside = [...order].filter((id) => roster.has(id)).slice(this.capacity);
      for (const id of outside) roster.delete(id);
    } else if (this.beforeMeeting) {
      this.booked = this.beforeMeeting;
      this.beforeMeeting = undefined;
    }
    const slots = new Map<number, Booking>();
    for (const [slot, role] of roles.entries())
      if (roster.delete(role)) {
        slots.set(slot, { id: role, role, slot });
      }
    // Existing passengers retain their model when the directory reorders
    // or a crew member with a dedicated station returns to the watch.
    const existing = this.booked
      .filter((b) => roster.has(b.id))
      .slice(0, this.capacity - slots.size);
    const pending = new Map<string, Role>();
    for (const person of existing) {
      roster.delete(person.id);
      if (person.slot < this.capacity && !slots.has(person.slot)) slots.set(person.slot, person);
      else pending.set(person.id, person.role);
    }
    const queue = [...pending.keys(), ...roster];
    let next = 0;
    for (let slot = 0; slot < this.capacity && next < queue.length; slot++) {
      if (slots.has(slot)) continue;
      const id = queue[next++]!;
      slots.set(slot, { id, role: pending.get(id) ?? roles[slot % roles.length]!, slot });
    }
    this.waiting = [...outside, ...queue.slice(next)];
    this.booked = [...slots.values()].sort((a, b) => a.slot - b.slot);
    return this.booked;
  }
}
