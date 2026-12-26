import { Cpu, MemoryStick } from "lucide-react";
import type { Machine, MachineResources } from "@contract";
import { useLocale } from "#locale";
import { useCrewCopy } from "./crewCopy";
import css from "./capacity.module.css";

const GiB = 1024 ** 3;

function useUnits() {
  const { language } = useLocale();
  const words = useCrewCopy();
  const { format } = new Intl.NumberFormat(language, { maximumFractionDigits: 2 });
  const plural = new Intl.PluralRules(language);
  const cores = (count: number) => {
    const forms = words.cores;
    const unit = plural.select(count);
    return unit === "one" ? forms.one : unit === "few" ? forms.few : forms.other;
  };
  return { words, format, cores };
}

export function MachineSpec({ resources, fallback }: { resources?: MachineResources; fallback: string }) {
  const { words, format, cores } = useUnits();
  const { processor, hostCpus, hostMemory } = resources ?? {};
  return <>{[
    processor,
    hostCpus && format(hostCpus) + " " + cores(hostCpus),
    hostMemory && format(hostMemory / GiB) + " " + words.gib,
  ].filter(Boolean).join(" · ") || fallback}</>;
}

export function ComputerTotals({ machines, resources }: {
  machines: readonly Machine[];
  resources: Record<string, MachineResources>;
}) {
  const { words, format, cores } = useUnits();
  let cpu = 0;
  let memory = 0;
  for (const machine of machines) {
    const host = resources[machine.id];
    // Older nodes may report only the Docker budget. Never mix it into a hardware total.
    if (!host?.hostCpus || !host.hostMemory) return null;
    cpu += host.hostCpus;
    memory += host.hostMemory;
  }
  if (!cpu) return null;
  return (
    <div className={css.totals} role="group" aria-label={words.totalResources} title={words.totalResources}>
      <span><Cpu aria-hidden /><strong>{format(cpu)}</strong> {cores(cpu)}</span>
      <span><MemoryStick aria-hidden /><strong>{format(memory / GiB)}</strong> {words.gib}</span>
    </div>
  );
}

export function MachineCapacity({ resources, detail = false }: { resources: MachineResources; detail?: boolean }) {
  const { words, format, cores } = useUnits();
  const { dockerCpus, dockerMemory, cpuPercent, ramPercent, hostCpus, hostMemory } = resources;

  function meter(memory: boolean, docker: number, share: number, host?: number) {
    const Icon = memory ? MemoryStick : Cpu;
    const name = memory ? words.memory : "CPU";
    const capacity = (value: number) => format(value) + " " + (memory ? words.gib : cores(value));
    // Docker may report more processors than the hardware: the share is of the larger of the two.
    const total = Math.max(host ?? 0, docker);
    const allocated = docker * share / 100;
    const fraction = total ? Math.min(100, allocated / total * 100) : 0;
    const percent = Math.round(fraction);
    const limit = docker < total ? "Docker " + capacity(docker) : "";
    const label = host ? name : name + " · Docker";
    const value = format(allocated) + " / " + capacity(total) + " · " + percent + "%";
    return (
      <div className={css.meter} data-memory={memory || undefined} title={limit || undefined}>
        <Icon aria-hidden />
        <div className={css.line}>
          <span className={css.name}>{label}</span>
          <span className={css.amount}><strong>{format(allocated)}</strong><span className={css.divider}>/</span>{capacity(total)}</span>
        </div>
        <span className={css.track} role="meter" aria-label={label + " · " + words.resources}
          aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent} aria-valuetext={limit ? value + " · " + limit : value}>
          <span className={css.segments}><span style={{ width: +fraction.toFixed(2) + "%" }} /></span>
          {limit && <span className={css.limit} style={{ left: +(docker / total * 100).toFixed(2) + "%" }} />}
        </span>
        <span className={css.percent}>{percent}%</span>
        {detail && limit && <span className={css.caption}>{limit}</span>}
      </div>
    );
  }
  return (
    <div className={css.capacity} data-detail={detail || undefined}>
      <div className={css.heading}>{words.resources}</div>
      {meter(false, dockerCpus, cpuPercent, hostCpus)}
      {meter(true, dockerMemory / GiB, ramPercent, hostMemory && hostMemory / GiB)}
    </div>
  );
}
