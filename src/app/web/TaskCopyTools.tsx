import { useId, useState } from "react";
import type { WorkItem } from "@contract";
import TaskCopies, { WorkingCopyButton } from "../../slices/shared/task-copies/ui/web";

/** The assignments panel owns the task selection. Keep inspection local to that particular card. */
function CopySection({ taskId, locked }: { taskId: string; locked: boolean }) {
  const [open, expand] = useState(false);
  const contents = useId();
  return (
    <div>
      <WorkingCopyButton type="button" aria-controls={contents} aria-expanded={open} onClick={() => expand(!open)} />
      <div id={contents} hidden={!open}>
        {open && <TaskCopies owner taskId={taskId} locked={locked} />}
      </div>
    </div>
  );
}

export function taskCopyTools(task: WorkItem, locked: boolean) {
  return <CopySection key={task.id} taskId={task.id} locked={locked} />;
}
