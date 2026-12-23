import { PlanPicker } from "./PlanPicker";
import { PROVIDER_NAMES } from "./catalog";
import {
  linkIssue,
  localInstallation,
  onlineInstallations,
  ownerFor,
  submit,
  type ConnectionProps,
} from "./connectionFlow";

// The introduction is pinned to the installation the captain is setting up.
// Crew may explicitly choose another confirmed online machine on the same form.
function Picker(props: ConnectionProps & { onSkip?: () => void }) {
  const { data, onSkip } = props;
  const local = localInstallation(data);
  const machines = onlineInstallations(data);
  const initial = onSkip ? local : (machines.find((m) => m.id === local?.id) ?? machines[0]);
  const failure =
    linkIssue(props) ??
    (!initial?.online ? "noInstallation" : !ownerFor(data, initial) ? "noOwner" : undefined);
  return (
    <PlanPicker
      data={data}
      machines={machines}
      initialMachine={initial?.id}
      busy={props.locked}
      failure={failure}
      onBack={props.cancel}
      onSkip={onSkip}
      onPick={(id, name, machineId) => submit(props, { provider: PROVIDER_NAMES[id], name }, machineId)}
    />
  );
}

export default function Connect(props: ConnectionProps) {
  return <Picker {...props} />;
}

export function FirstConnection({ skip, ...props }: ConnectionProps & { skip: () => void }) {
  return <Picker {...props} onSkip={skip} />;
}
