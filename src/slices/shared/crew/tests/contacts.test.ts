import { expect, it, vi } from "vitest";
import type { Directory, Session } from "@contract";
import { buildHostContacts, namedCrew } from "../ui/web/contacts";
import { initialTeam, localizeTeam } from "../ui/web/staffing";
import { mergePeople } from "../ui/web/people";

it("passes no fixed first officer portrait before hiring and preserves Rosa (id mira, avatar 0) separate from captain", () => {
    const labels = { off: "No subscription", away: "Off the ship", board: "On board" };
    const beforeHire = buildHostContacts({
      directory: initialTeam(),
      roster: [],
      items: [],
      dismissed: [],
      labels,
    });
    expect(beforeHire.bridgeContacts).toEqual({});
    expect(beforeHire.contacts.captain).toBeDefined();
    expect(beforeHire.contacts.mira).toBeUndefined();

    const session: Session = {
      user: { id: "captain", name: "Alex", email: "alex@example.com", owner: true },
      members: [{ id: "captain", name: "Alex", email: "alex@example.com", owner: true }],
      external: false,
      setup: false,
      instance: "Keel",
    };
    const withRosa: Directory = {
      machines: [{ id: "local", name: "Keel", platform: "Docker", online: true, ownerId: "captain" }],
      subscriptions: [
        {
          id: "sub-1",
          name: "Qwen Local",
          provider: "Qwen",
          ownerId: "captain",
          machineId: "local",
          profileId: "prof-qwen",
          enabled: true,
        },
      ],
      members: [
        { id: "captain", kind: "human", name: "Alex", role: "Captain" },
        {
          id: "mira",
          kind: "agent",
          name: "Rosa",
          role: "Team coordinator",
          avatar: 0,
          subscriptionId: "sub-1",
          machineId: "local",
        },
      ],
    };

    const merged = mergePeople(withRosa, session);
    const mergedRosa = merged.members.find((m) => m.id === "mira");
    expect(mergedRosa?.name).toBe("Rosa");
    expect(mergedRosa?.avatar).toBe(0);

    for (const lang of ["en", "ru", "pt-BR"] as const) {
      const localized = namedCrew(withRosa, session, lang);
      const rosa = localized.members.find((m) => m.id === "mira");
      const captain = localized.members.find((m) => m.id === "captain");
      expect(rosa?.name).toBe("Rosa");
      expect(rosa?.avatar).toBe(0);
      expect(captain?.kind).toBe("human");
      expect(captain?.name).toBe("Alex");
    }

    const localizedRu = localizeTeam(withRosa, "ru");
    const built = buildHostContacts({
      directory: localizedRu,
      roster: [],
      items: [],
      dismissed: [],
      labels,
    });
    expect(built.contacts.mira?.name).toBe("Rosa");
    expect(built.contacts.mira?.avatar).toBe(0);
    expect(built.contacts.mira?.position).toBe("0% 0%");
    expect(built.contacts.mira?.gender).toBe("female");
    expect(built.contacts.mira?.image).toBeTruthy();
    expect(built.contacts.mira?.online).toBe(true);
    expect(built.bridgeContacts.mira).toEqual(built.contacts.mira);
    expect(built.contacts.captain?.name).toBe("Alex");
    expect(built.bridgeContacts.captain).toBeUndefined();

    const customPhoto = "data:image/png;base64,iVBORw0KGgo=";
    const withPhoto: Directory = {
      ...withRosa,
      members: withRosa.members.map((m) => (m.id === "mira" ? { ...m, photo: customPhoto } : m)),
    };
    const photoBuilt = buildHostContacts({
      directory: withPhoto,
      roster: [],
      items: [],
      dismissed: [],
      labels,
    });
    expect(photoBuilt.contacts.mira?.name).toBe("Rosa");
    expect(photoBuilt.contacts.mira?.image).toBe(customPhoto);
    expect(photoBuilt.contacts.mira?.position).toBeUndefined();
});

it("gives an agent one picture: their own photo, else the face of their body, else the drawn portrait", () => {
  const face = "/scene/assets/people/f02.webp?v=1";
  const photo = "data:image/png;base64,iVBORw0KGgo=";
  const build = (own?: string, faces?: Record<string, string>) =>
    buildHostContacts({
      directory: { machines: [], subscriptions: [], members: [{ id: "mira", kind: "agent", name: "Rosa", role: "r", avatar: 6, ...(own && { photo: own }) }] },
      roster: [],
      items: [],
      dismissed: [],
      labels: { off: "", away: "", board: "" },
      faces,
    }).contacts.mira!;
  // A whole picture: no place on a sheet is left to cut it by.
  for (const [contact, image] of [[build(undefined, { mira: face }), face], [build(photo, { mira: face }), photo]] as const) {
    expect(contact).toMatchObject({ image, gender: "male" });
    expect(contact.position).toBeUndefined();
    expect(contact.avatar).toBeUndefined();
  }
  expect(build()).toMatchObject({ avatar: 6, position: "25% 25%" });
});

it("saves the crew to the project when there is one", async () => {
  const { saveTeam } = await import("../ui/web/savedTeam");
  const put = vi.fn(async () => true);
  saveTeam({ put }, initialTeam());
  expect(put).toHaveBeenCalledWith("shared/crew", initialTeam(), undefined);
});

it("a profile changes when the name differs or the e-mail differs beyond case", async () => {
  const { profileChanged } = await import("../ui/web/people");
  const user = { name: "Ann", email: "ann@x.io" };
  expect(profileChanged(user, { name: "Ann", email: "ANN@x.io" })).toBe(false);
  expect(profileChanged(user, { name: "Anna", email: "ann@x.io" })).toBe(true);
  expect(profileChanged(user, { name: "Ann", email: "a@x.io" })).toBe(true);
});

it("uses the linked provider mark for the agent without exposing profile URLs", () => {
  const directory: Directory = {
    members: [
      { id: "captain", name: "Alex", role: "Captain", kind: "human" },
      { id: "mira", name: "Maya", role: "Officer", kind: "agent", subscriptionId: "s" },
    ],
    machines: [],
    subscriptions: [{ id: "s", name: "Private", ownerId: "captain", provider: "Antigravity", enabled: true }],
  };
  const contacts = () => buildHostContacts({
    directory, roster: [], items: [], dismissed: [], labels: { off: "Offline", away: "Away", board: "On board" },
  }).bridgeContacts;
  expect(contacts().captain).toBeUndefined();
  const first = contacts().mira!.providerMark;
  expect(first).toBeTruthy();
  directory.subscriptions[0]!.provider = "ChatGPT";
  expect(contacts().mira!.providerMark).toBeTruthy();
  expect(contacts().mira!.providerMark).not.toBe(first);
  directory.subscriptions[0]!.provider = "https://other.invalid/logo";
  expect(contacts().mira!.providerMark).toBeUndefined();
});
