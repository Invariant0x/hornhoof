import { Button, CutFrame } from "#controls";
import { useCrewCopy } from "./crewCopy";
import { useLayoutEffect, useRef, useState, type DragEvent } from "react";
import type { Directory, Member } from "@contract";
import { Check, X } from "lucide-react";
import { moveMember, resetSettings, type Destination } from "./directory";
import { useCopy } from "#locale";
import { profileCopy } from "./profileCopy";
import css from "./roster.module.css";

export type Target = { id: string; title: string; detail?: string; disabled?: boolean };
type MoveProps = {
  data: Directory;
  field: Destination;
  targets: Target[];
  source: (member: Member) => string;
  locked: boolean;
  change: (next: Directory, notice: string) => void;
};

export function useTransfers({ data, field, targets, source, locked, change }: MoveProps) {
  const words = useCrewCopy();
  const profile = useCopy(profileCopy);
  const [dragging, drag] = useState<string>();
  const [hover, highlight] = useState<string>();
  const [menu, open] = useState<string>();
  const member = data.members.find((m) => m.id === dragging);
  const picked = data.members.find((m) => m.id === menu);
  const label = field === "department" ? words.moveDepartment : words.moveSubscription;
  const clear = () => {
    drag(undefined);
    highlight(undefined);
  };
  function canMove(person: Member, id: string) {
    return (
      person.kind === "agent" &&
      !locked &&
      source(person) !== id &&
      targets.some((target) => target.id === id && !target.disabled)
    );
  }
  function move(person: Member, id: string) {
    const target = targets.find((t) => t.id === id);
    if (!target || !canMove(person, id)) return;
    const next = moveMember(data, person.id, field, id);
    if (next === data) return;
    // A reset of the model is said aloud: "Model: Automatic".
    const reset = field === "subscriptionId" && resetSettings(person, next.members.find((m) => m.id === person.id) ?? person);
    change(next, person.name + " · " + target.title + (reset ? " · " + profile.model + ": " + profile.automatic : ""));
  }
  function grip(person: Member) {
    const text = label + " · " + person.name;
    return {
      title: text,
      "aria-label": text,
      "aria-haspopup": "dialog" as const,
      disabled: locked || person.kind !== "agent",
      onClick: () => {
        if (!locked && person.kind === "agent") open(person.id);
      },
    };
  }
  function handle(person: Member) {
    return {
      draggable: !locked && person.kind === "agent",
      "data-carry": dragging === person.id,
      onDragStart(event: DragEvent) {
        if (locked || person.kind !== "agent") {
          event.preventDefault();
          return;
        }
        // The transfer payload is only a browser marker. Never accept a member
        // id from a file, browser tab or another directory.
        event.dataTransfer.effectAllowed = "move";
        event.dataTransfer.setData("application/x-hornhoof-crew", "move");
        drag(person.id);
      },
      onDragEnd: clear,
    };
  }
  function target(id: string) {
    const eligible = member && canMove(member, id);
    return {
      "data-target": eligible ? (hover === id ? "ready" : "available") : undefined,
      onDragOver(event: DragEvent) {
        if (!eligible) return;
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
        clear();
        if (eligible) move(member, id);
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
        member={picked}
        current={source(picked)}
        targets={targets}
        cancel={() => open(undefined)}
        choose={(id) => {
          open(undefined);
          move(picked, id);
        }}
      />
    ),
  };
}

function Chooser({
  member,
  title,
  current,
  targets,
  cancel,
  choose,
}: {
  member: Member;
  title: string;
  current: string;
  targets: Target[];
  cancel: () => void;
  choose: (id: string) => void;
}) {
  const words = useCrewCopy();
  const ref = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const dialog = ref.current!;
    dialog.showModal();
    return () => dialog.close();
  }, []);
  return (
    <dialog
      className={css.chooser}
      ref={ref}
      aria-label={title + " · " + member.name}
      onKeyDown={(event) => {
        if (event.key === "Escape") event.stopPropagation();
      }}
      onCancel={(e) => {
        e.stopPropagation();
        e.preventDefault();
        cancel();
      }}
      onClick={(e) => {
        if (e.target === ref.current) cancel();
      }}
    >
      <CutFrame as="div">
        <header>
          <span>
            <small>{title}</small>
            <strong>{member.name}</strong>
          </span>
          <Button variant="ghost" aria-label={words.closeChooser} onClick={cancel}>
            <X />
          </Button>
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
                <small>{words.disabled}</small>
              ) : null}
            </button>
          ))}
        </div>
      </CutFrame>
    </dialog>
  );
}
export type Transfers = ReturnType<typeof useTransfers>;
