import { PlanPicker } from "./PlanPicker";
import { PROVIDER_NAMES } from "./catalog";
import {
  linkIssue,
  localInstallation,
  onlineInstallations,
  readerOf,
  standsOn,
  submit,
  type ConnectionProps,
} from "./connectionFlow";

// The introduction is pinned to the installation the captain is setting up.
// Crew may explicitly choose another confirmed online machine on the same form.
export default function Connect(props: ConnectionProps & { onSkip?: () => void; onComputers?: () => void }) {
  const { data, onSkip, onComputers } = props;
  const local = localInstallation(data);
  // The new subscription is the reader's own: it goes to a computer of theirs.
  const viewer = readerOf(data, props.viewer);
  const machines = onlineInstallations(data).filter((m) => standsOn(data, viewer, m.id));
  const initial = onSkip ? local : (machines.find((m) => m.id === local?.id) ?? machines[0]);
  const none = !data.machines.some((m) => standsOn(data, viewer, m.id));
  const failure = linkIssue(props) ?? (!initial?.online ? (none ? "noComputer" : "noInstallation") : undefined);
  return (
    <PlanPicker
      data={data}
      machines={machines}
      initialMachine={initial?.id}
      locked={props.locked}
      failure={failure}
      onBack={props.cancel}
      onComputers={onComputers}
      onSkip={onSkip}
      onPick={(id, name, machineId) => submit(props, { provider: PROVIDER_NAMES[id], name }, machineId)}
    />
  );
}

export function FirstConnection({ skip, ...props }: ConnectionProps & { skip: () => void }) {
  return <Connect {...props} onSkip={skip} />;
}
