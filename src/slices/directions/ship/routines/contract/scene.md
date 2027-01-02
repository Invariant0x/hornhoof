# Ship scene · v1

One installation owns one scene process, one authoritative clock and one save.
The package is the release `world-<version>` that `world.json` of the server names.
The updater downloads it into `<private>/update/world/<version>`, outside the web
root; until it is there, GET runtime answers `starting`, with `percent` of the
download while it is on its way, and the bridge shows how far it is. A download that failed answers its code instead, and the bridge offers to try
again (POST runtime); by itself it is tried again in half an hour. The application gives the package only its roster,
save directory, protocol and loopback socket. An installation that takes no releases and has no package there selects the classic bridge. A mounted build never starts that simulation.

## HTTP and workers

All paths are relative to /api/directions/ship/routines/ and require a session.

- GET runtime describes availability, version and exceptions to the usual
  mapping from member ID to body ID. The browser never sees the host port,
  launch key, profile configuration, saves or filesystem paths.
- GET scene/{file} serves the package workers and their assets. The page starts
  link.js and view.js, gives them a MessageChannel and transfers one canvas.
  It owns its menus, camera input and chat. A covered bridge rests both ports.
- The optional viewer message `{ kind: "uniforms", marks }` replaces all current marks.
  Each entry contains `people` (physical resident IDs) and `rgba` (256 × 256 sRGB pixels,
  four bytes per pixel, top row first, transparent around the mark). An empty list clears all
  marks. The square covers the print of the shirt's back. A resident without a subscription
  gets the Hornhoof mark. The one entry with `chest: true` and no people is the mark on the chest
  of everybody whose clothes have a place for it; it is always Hornhoof's. Only the viewer receives these images. Nothing about the account is
  saved in the world.
- GET scene/live upgrades a same-origin request. The platform closes the stream
  on session expiry or revocation. Viewers may read positions and seat state.
  The captain may also toggle a cabin part while the game is running. Only
  the server can change the clock or issue a construction plan.
- GET character/{id} exposes the personal card to the owner and the member.
  This request never advances a world or sends a letter.

## Crew and yard

Connect to the closed package over crew-letters/1. Keep the package's own
captain, reserve his body, preserve project IDs and keep membership in sync.
The member called Ivan has the body `ivan`; the first officer has the role `captain`
and so the pilot's chair, in their own body. Without a mind the body waits. Do not dispatch legacy orders, run routines,
start an AI process from the picture or parse anyone's terminal.

A visible bridge asks GET / as the classic one does and gets 204; a hidden or
closed page asks nothing. While it asks, the ship, not the package, sends each
agent the letter of a free moment: soon after they come, then every 30 minutes,
not before the last one is read and not into a turn. It needs an approved goal,
the game mode and no pause. An agent in a turn at its time waits for the next.

The yard supplies installed_plan over the service grant. On a fitted ship
it includes the centre (0), port (29) and starboard (30) runs, the four
perpendicular crossings (31 to 34), the hold (28) and paid placements.
The side runs are named destinations. The centre and the crossings
appear as connections. No private contents are exposed by the public map.
Each installed entrance produces one link. A compartment with several
entrances has one ID and appears once, including when one link comes from
a transverse passage. The four side-run end ports are 29.0, 29.2, 30.0
and 30.2. No station is supplied at a fixed end.
A browser may send a placement or item draft to its own view worker.
A placement contains the main link and any additional links. Only the
saved installation adds them to the navigable deck.
The bridge sets the reference and bounds of the zoom dial in its view
options. An inspection reports the actual magnification to the page.
A rear command sets an absolute bearing independent of prior turns.
A room can omit unused local hatch directions with `closed` (empty on
older saves). The worker projects the four wall grips, unprojects a drag
with its edge index, and reports the pinch level for the bridge dial.
Editor magnification belongs to the draft. No
draft creates physical geometry on the server. The next plan reuses the
existing process. On restart check that saved rooms form a subset before
calling the plan and match it afterwards.

With the package, go_aboard returns the caller's own activity and
the installed layout. Project only room id, title, centre, neighbours and
canonical destination. Return no residents, inventory or private facts on
the map. A destination is a stable identifier, independent of UI language.
A submitted action names only the authenticated caller's body. Acceptance
acknowledges receipt. The crew member can check their own position later.

The product pause, confirmed goal, crew and order ledger stay authoritative.
The package keeps poses, the open world and the flight phase. End the child
by closing its input and waiting for its save before the product exits.

The product reads one person's experience over the private pipe with `sense`,
the current ship, person, life, epoch and a request id. The receipt contains
that body's room, activity, known subjects and actions. A read never advances
a sequence, receives a pending letter or issues a deed. No viewer receives
private senses.

The optional `action` of `go_aboard` names one native physical verb. With
only `to` it is still a walk. With neither field it is an observation.
The host retains authority over posture, hands, targets and routes. The
map contains only the public layout even when the caller knows an item.

Only the recipient can see an active offer. The observation names the giver
and the item while the hand is extended. Reading an offer does not take the
item, retry a command or tell the recipient how to decide.

A `took` receipt of an `act` (`{"v":1,"kind":"took","ok":true,"re":"go-..."}`)
means acceptance only and reaches the agent as
`{"accepted":true,"id":"<re>","phase":"accepted"}`; a refused one stays a
refusal. The body of a later `sense` may carry `intent` beside the other facts
of the own body: `id` of that request, `goal` as its single step, `phase`
(`accepted`, `started`, `completed`, `cancelled` or `refused`) and an optional
`reason`. A world without it answers with the body alone.
