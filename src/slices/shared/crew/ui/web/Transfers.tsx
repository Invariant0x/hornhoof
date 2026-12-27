import { CloseButton, CutFrame, Modal } from "#controls";
import { useCrewCopy } from "./crewCopy";
import { useState, type DragEvent } from "react";
import type { Directory, Member } from "@contract";
import { Check } from "lucide-react";
import { moveMember, resetSettings, type Destination } from "./directory";
import { useCopy } from "#locale";
import { profileCopy } from "./profileCopy";
import css from "./roster.module.css";

export type Target = { id: string; title: string; detail?: string; disabled?: boolean };
/** What a card dropped on an unavailable target says: the target's name and why it cannot take the card. */
export function refusedDrop(
  targets: readonly Target[],
  id: string,
  name: string,
  words: { dropRefused: string },
  /** A computer's own reason, `{name}` for its title. */
  offline?: string,
): string | undefined {
  const target = targets.find((t) => t.id === id);
  if (!target?.disabled) return;
  return offline ? offline.replace("{name}", target.title) : name + " · " + target.title + " · " + words.dropRefused;
}

export type MoveProps = {
  data: Directory;
  field: Destination;
  targets: Target[];
  source: (member: Member) => string;
  locked: boolean;
  change: (next: Directory, notice: string) => void;
  /** Shows a notice without changing the directory (the same line `change` writes to). */
  say?: (notice: string) => void;
  /** F98: the targets are computers, and the move is not a change of one field of the record. */
  carry?: (member: Member, id: string) => void;
  /** A target that this member is not offered at all. */
  fits?: (member: Member, id: string) => boolean;
  /** Whether this member may be moved by the one who reads at all. */
  may?: (member: Member) => boolean;
};

export function useTransfers({ data, field, targets, source, locked, change, say, carry, fits = () => true, may = () => true }: MoveProps) {
  const words = useCrewCopy();
  const profile = useCopy(profileCopy);
  const [dragging, drag] = useState<string>();
  const [hover, highlight] = useState<string>();
  const [menu, open] = useState<string>();
  const member = data.members.find((m) => m.id === dragging);
  const picked = data.members.find((m) => m.id === menu);
  const label = carry ? words.moveComputer : field === "department" ? words.moveDepartment : words.moveSubscription;
  const clear = () => {
    drag(undefined);
    highlight(undefined);
  };
  const still = (person: Member) => locked || person.kind !== "agent" || !may(person);
  function canMove(person: Member, id: string) {
    return (
      !still(person) &&
      source(person) !== id &&
      fits(person, id) &&
      targets.some((target) => target.id === id && !target.disabled)
    );
  }
  function move(person: Member, id: string) {
    const target = targets.find((t) => t.id === id);
    if (!target || !canMove(person, id)) return;
    if (carry) return carry(person, id);
    const next = moveMember(data, person.id, field, id);
    if (next === data) return;
    // A reset of the model is said aloud: the new subscription decides the model and effort.
    const reset = field === "subscriptionId" && resetSettings(person, next.members.find((m) => m.id === person.id) ?? person);
    change(next, person.name + " · " + target.title + (reset ? " · " + profile.modelReset : ""));
  }
  function grip(person: Member) {
    const text = label + " · " + person.name;
    return {
      title: text,
      "aria-label": text,
      "aria-haspopup": "dialog" as const,
      disabled: still(person),
      onClick: () => {
        if (still(person)) return;
        // F98: the answer to the move before goes when the next one is begun.
        say?.("");
        open(person.id);
      },
    };
  }
  function handle(person: Member) {
    return {
      draggable: !still(person),
      "data-carry": dragging === person.id,
      onDragStart(event: DragEvent) {
        if (still(person)) {
          event.preventDefault();
          return;
        }
        // The transfer payload is only a browser marker. Never accept a member
        // id from a file, browser tab or another directory.
        event.dataTransfer.effectAllowed = "move";
        event.dataTransfer.setData("application/x-hornhoof-crew", "move");
        drag(person.id);
        say?.("");
      },
      onDragEnd: clear,
    };
  }
  /** `row`: the records a row stands for. An agent of one of them is at home there, whichever `id` is. */
  function target(id: string, row?: readonly string[]) {
    const home = !!member && !!row?.includes(source(member));
    const eligible = member && !home && canMove(member, id);
    return {
      "data-target": eligible ? (hover === id ? "ready" : "available") : undefined,
      onDragOver(event: DragEvent) {
        if (!member) return;
        // A target inside another (a computer's line in its row) answers alone.
        event.stopPropagation();
        // A card over an unavailable subscription still receives the drop, so that it can say why it stays.
        if (!eligible) {
          highlight(undefined);
          if (!locked && field === "subscriptionId" && targets.some((t) => t.id === id && t.disabled)) {
            event.preventDefault();
            event.dataTransfer.dropEffect = "move";
          }
          return;
        }
        event.preventDefault();
        event.dataTransfer.dropEffect = "move";
        if (hover !== id) highlight(id);
      },
      onDragLeave(event: DragEvent) {
        if (event.relatedTarget instanceof Node && event.currentTarget.contains(event.relatedTarget))
          return;
        if (hover === id) highlight(undefined);
      },
      onDrop(event: DragEvent) {
        if (!member) return;
        event.preventDefault();
        event.stopPropagation();
        clear();
        if (eligible) move(member, id);
        else if (field === "subscriptionId" && !locked && !home) {
          const why = refusedDrop(targets, id, member.name, words, carry && words.moveOffline);
          if (why) say?.(why);
        }
      },
    };
  }
  return {
    handle,
    grip,
    target,
    chooser: !locked && picked && (
      <Chooser
        title={label}
        name={picked.name}
        current={source(picked)}
        targets={targets.filter((t) => t.id === source(picked) || fits(picked, t.id))}
        unavailable={carry ? words.offline : words.disabled}
        cancel={() => open(undefined)}
        choose={(id) => {
          open(undefined);
          move(picked, id);
        }}
      />
    ),
  };
}

export function Chooser({
  name,
  title,
  current,
  targets,
  unavailable,
  cancel,
  choose,
}: {
  /** Whom or what the choice is about. */
  name: string;
  title: string;
  current: string;
  targets: Target[];
  unavailable: string;
  cancel: () => void;
  choose: (id: string) => void;
}) {
  const words = useCrewCopy();
  return (
    <Modal className={css.chooser} aria-label={title + " · " + name} onClose={cancel}>
      <CutFrame as="div">
        <header>
          <span>
            <small>{title}</small>
            <strong>{name}</strong>
          </span>
          <CloseButton label={words.closeChooser} onClick={cancel} />
        </header>
        <div className={css.options}>
          {targets.map((target) => (
            <button
              key={target.id}
              type="button"
              aria-current={target.id === current ? true : undefined}
              disabled={target.id === current || target.disabled}
              onClick={() => choose(target.id)}
            >
              <span>
                <strong>{target.title}</strong>
                {target.detail && <small>{target.detail}</small>}
              </span>
              {target.id === current ? (
                <Check />
              ) : target.disabled ? (
                <small>{unavailable}</small>
              ) : null}
            </button>
          ))}
        </div>
      </CutFrame>
    </Modal>
  );
}
export type Transfers = ReturnType<typeof useTransfers>;
