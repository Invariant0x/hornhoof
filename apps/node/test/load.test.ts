import { describe, expect, it } from 'vitest';
import { machineLoad, programWorkers } from '../src/load.js';

const GIB = 1024 ** 3;
const UNAVAILABLE = { ioPressure: { state: 'unavailable' }, diskTemp: { state: 'unavailable' } } as const;
const files = (all: Record<string, string>) => (path: string) => all[path] ?? null;
const dirs = (all: Record<string, string[]>) => (path: string) => all[path] ?? [];

describe("a node's machine load", () => {
  it('counts the memory Linux can give a new program, with the cache it can drop', () => {
    const read = files({ '/proc/meminfo': 'MemTotal:       16777216 kB\nMemFree:         1048576 kB\nMemAvailable:    8388608 kB\n', '/sys/fs/cgroup/memory.max': 'max\n' });
    expect(machineLoad({ read, cpus: 8, load: 2.5 })).toMatchObject({ cpus: 8, load: 2.5, memFree: 8 * GIB, memTotal: 16 * GIB });
  });

  it("keeps to the container's memory limit when it has one", () => {
    const read = files({
      '/proc/meminfo': 'MemTotal:       16777216 kB\nMemAvailable:    8388608 kB\n',
      '/sys/fs/cgroup/memory.max': `${4 * GIB}\n`,
      '/sys/fs/cgroup/memory.current': `${1 * GIB}\n`,
    });
    expect(machineLoad({ read, cpus: 4, load: 0.5 })).toMatchObject({ memFree: 3 * GIB, memTotal: 4 * GIB });
  });

  it('takes what the system says is free where there is no /proc, and marks IO pressure and disk temperature unavailable', () => {
    expect(machineLoad({ read: () => null, cpus: 10, load: 1, free: 6 * GIB, total: 32 * GIB })).toMatchObject({
      cpus: 10,
      load: 1,
      memFree: 6 * GIB,
      memTotal: 32 * GIB,
      ...UNAVAILABLE,
    });
  });

  it('reads Linux IO pressure and NVMe composite temperature with hardware limits, ignoring secondary sensors without valid limits', () => {
    const read = files({
      '/proc/meminfo': 'MemTotal:       16777216 kB\nMemAvailable:    8388608 kB\n',
      '/proc/pressure/io': 'some avg10=12.50 avg60=38.00 avg300=44.25 total=80000\nfull avg10=7.25 avg60=28.50 avg300=33.00 total=42000\n',
      '/sys/class/nvme/nvme0/hwmon2/temp1_input': '79400\n',
      '/sys/class/nvme/nvme0/hwmon2/temp1_max': '83500\n',
      '/sys/class/nvme/nvme0/hwmon2/temp1_crit': '86500\n',
      '/sys/class/nvme/nvme0/hwmon2/temp2_input': '98200\n',
      '/sys/class/nvme/nvme0/hwmon2/temp2_max': '65000000\n',
    });
    const list = dirs({
      '/sys/class/nvme': ['nvme0'],
      '/sys/class/nvme/nvme0': ['hwmon2'],
      '/sys/class/nvme/nvme0/hwmon2': ['temp1_input', 'temp1_max', 'temp1_crit', 'temp2_input', 'temp2_max'],
    });
    const reported = machineLoad({ read, list, cpus: 12, load: 3.5, disk: () => null, env: {} });
    expect(reported.ioPressure).toEqual({
      state: 'measured',
      some: { avg10: 12.5, avg60: 38, avg300: 44.25 },
      full: { avg10: 7.25, avg60: 28.5, avg300: 33 },
    });
    expect(reported.diskTemp).toEqual({
      state: 'measured',
      celsius: 79.4,
      maxCelsius: 83.5,
      critCelsius: 86.5,
    });

    /* When a secondary sensor carries its own valid firmware threshold and exceeds it further, that sensor wins. */
    const withCalibratedSecond = files({
      '/proc/meminfo': 'MemTotal:       16777216 kB\nMemAvailable:    8388608 kB\n',
      '/sys/class/nvme/nvme0/hwmon2/temp1_input': '65000\n',
      '/sys/class/nvme/nvme0/hwmon2/temp1_max': '83000\n',
      '/sys/class/nvme/nvme0/hwmon2/temp2_input': '104000\n',
      '/sys/class/nvme/nvme0/hwmon2/temp2_max': '105000\n',
    });
    expect(machineLoad({ read: withCalibratedSecond, list, cpus: 16, load: 1, disk: () => null, env: {} }).diskTemp).toEqual({
      state: 'measured',
      celsius: 104,
      maxCelsius: 105,
      critCelsius: null,
    });

    const fallbackDevice = machineLoad({
      read: files({
        '/proc/pressure/io': 'some avg10=1.00\n',
        '/sys/class/nvme/nvme0/device/hwmon0/temp1_input': '62500\n',
      }),
      list: dirs({
        '/sys/class/nvme': ['nvme0'],
        '/sys/class/nvme/nvme0': ['subsystem'],
        '/sys/class/nvme/nvme0/device': ['hwmon0'],
        '/sys/class/nvme/nvme0/device/hwmon0': ['temp1_input'],
      }),
      cpus: 8,
      load: 0.5,
      free: 4 * GIB,
      total: 16 * GIB,
      disk: () => null,
      env: {},
    });
    expect(fallbackDevice.ioPressure).toEqual({ state: 'unavailable' });
    expect(fallbackDevice.diskTemp).toEqual({ state: 'measured', celsius: 62.5, maxCelsius: null, critCelsius: null });
  });

  it("reads how many processes the machine's kernel killed for want of memory, and nothing where there is no /proc", () => {
    const read = files({ '/proc/meminfo': 'MemTotal:       16777216 kB\nMemAvailable:    8388608 kB\n', '/proc/vmstat': 'drop_slab 0\noom_kill 26\nnuma_pte_updates 0\n' });
    expect(machineLoad({ read, cpus: 16, load: 2.84 }).oomKills).toBe(26);
    expect(machineLoad({ read: () => null, cpus: 10, load: 1, free: 6 * GIB, total: 32 * GIB }).oomKills).toBeUndefined();
    expect(machineLoad({ read: files({ '/proc/vmstat': 'drop_slab 0\n' }), cpus: 10, load: 1, free: 6 * GIB, total: 32 * GIB }).oomKills).toBeUndefined();
  });

  it("names the machine's processor, the disk its folder is on, and what the machine has when the node runs in a smaller system", () => {
    const read = files({ '/proc/meminfo': 'MemTotal:       8388608 kB\nMemAvailable:    4194304 kB\n' });
    const disk = () => ({ free: 120 * GIB, total: 460 * GIB });
    const env = { HORNHOOF_HOST_CPU: 'Apple M2 Pro', HORNHOOF_HOST_CPUS: '10', HORNHOOF_HOST_MEMORY: String(32 * GIB) };
    expect(machineLoad({ read, cpus: 4, load: 1, cpuModel: '', disk, env })).toEqual({
      cpus: 4,
      load: 1,
      memFree: 4 * GIB,
      memTotal: 8 * GIB,
      cpuModel: 'Apple M2 Pro',
      diskFree: 120 * GIB,
      diskTotal: 460 * GIB,
      hostCpus: 10,
      hostMemory: 32 * GIB,
      ...UNAVAILABLE,
    });
  });

  it('names its own processor and leaves out what it cannot tell', () => {
    const load = machineLoad({ read: () => null, cpus: 8, load: 0, free: GIB, total: 2 * GIB, cpuModel: 'AMD EPYC 7B13', disk: () => null, env: { HORNHOOF_HOST_CPUS: 'many' } });
    expect(load).toEqual({ cpus: 8, load: 0, memFree: GIB, memTotal: 2 * GIB, cpuModel: 'AMD EPYC 7B13', ...UNAVAILABLE });
  });

  it('names no processor when the system calls it unknown, as Linux on arm64 does in Docker on a Mac', () => {
    const load = machineLoad({ read: () => null, cpus: 10, load: 0, free: GIB, total: 2 * GIB, cpuModel: 'unknown', disk: () => null, env: {} });
    expect(load).toEqual({ cpus: 10, load: 0, memFree: GIB, memTotal: 2 * GIB, ...UNAVAILABLE });
    expect(machineLoad({ read: () => null, cpus: 10, cpuModel: 'Unknown CPU', disk: () => null, env: { HORNHOOF_HOST_CPU: 'Apple M5' } }).cpuModel).toBe('Apple M5');
  });

  it('identifies the physical host and reports its un-clamped load and memory alongside the container load', () => {
    const base = {
      '/proc/sys/kernel/random/boot_id': 'f5cf03f6-ca13-4dd0-a96c-4214f39198fb\n',
      '/proc/cpuinfo': Array.from({ length: 16 }, (_, i) => `processor\t: ${i}\n`).join('\n'),
      '/proc/meminfo': 'MemTotal:       16777216 kB\nMemAvailable:    8388608 kB\n',
      '/sys/fs/cgroup/memory.max': `${4 * GIB}\n`,
      '/sys/fs/cgroup/memory.current': `${1 * GIB}\n`,
    };
    const first = machineLoad({ read: files(base), cpus: 4, load: 6.25, cpuModel: '', disk: () => null, env: {} });
    const second = machineLoad({ read: files({ ...base, '/sys/fs/cgroup/memory.current': `${2 * GIB}\n` }), cpus: 8, load: 6.25, cpuModel: '', disk: () => null, env: {} });
    const other = machineLoad({ read: files({ ...base, '/proc/sys/kernel/random/boot_id': '11111111-2222-3333-4444-555555555555\n' }), cpus: 4, load: 6.25, cpuModel: '', disk: () => null, env: {} });

    expect(first.host).toMatch(/^[0-9a-f]{64}$/);
    expect(first.host).not.toContain('f5cf03f6');
    expect(second.host).toBe(first.host);
    expect(other.host).not.toBe(first.host);
    expect(first).toEqual({
      cpus: 4,
      load: 6.25,
      memFree: 3 * GIB,
      memTotal: 4 * GIB,
      host: first.host,
      hostCpus: 16,
      hostLoad: 6.25,
      hostMemFree: 8 * GIB,
      hostMemory: 16 * GIB,
      ...UNAVAILABLE,
    });

    const withoutBootId = machineLoad({ read: files({ ...base, '/proc/sys/kernel/random/boot_id': '   \n' }), cpus: 4, load: 0.5, cpuModel: '', disk: () => null, env: {} });
    expect(withoutBootId).toEqual({ cpus: 4, load: 0.5, memFree: 3 * GIB, memTotal: 4 * GIB, ...UNAVAILABLE });
  });
});

/* The kernel's sensors under /sys/class/hwmon, each folder named for its driver, with temperatures in thousandths of a degree:
   [now, the limit the sensor names] each, the limit left out where it names none. */
function sensors(dirs: Record<string, { name: string; temps: [number, number?][] }>) {
  const all: Record<string, string> = {};
  const lists: Record<string, string[]> = { '/sys/class/hwmon': Object.keys(dirs) };
  for (const [dir, { name, temps }] of Object.entries(dirs)) {
    const at = `/sys/class/hwmon/${dir}`;
    all[`${at}/name`] = `${name}\n`;
    lists[at] = ['name'];
    temps.forEach(([now, max], i) => {
      all[`${at}/temp${i + 1}_input`] = `${now}\n`;
      lists[at]!.push(`temp${i + 1}_input`);
      if (max === undefined) return;
      all[`${at}/temp${i + 1}_max`] = `${max}\n`;
      lists[at]!.push(`temp${i + 1}_max`);
    });
  }
  return { read: (path: string) => all[path] ?? null, list: (path: string) => lists[path] ?? [] };
}

/* #2295: one browser part on all the cores of a machine heated its disk; a disk says itself how hot it may get. */
describe("the heat of a node's disks", () => {
  it('names the hottest disk against the limit it sets itself, and no other sensor', () => {
    const { read, list } = sensors({
      hwmon0: { name: 'nvme', temps: [[71_360, 70_000], [75_000, 85_000]] },
      hwmon1: { name: 'k10temp', temps: [[95_000, 70_000]] },
      hwmon2: { name: 'drivetemp', temps: [[40_000, 60_000]] },
    });
    expect(machineLoad({ read, list, cpus: 8, load: 1 }).diskHeat).toEqual({ celsius: 71.4, limit: 70, hot: true });
  });

  it('stays hot until it cooled 5 degrees below its limit', () => {
    const at = (now: number) => sensors({ hwmon0: { name: 'nvme', temps: [[now, 70_000]] } });
    expect(machineLoad({ ...at(66_000), hot: true, cpus: 8, load: 1 }).diskHeat).toEqual({ celsius: 66, limit: 70, hot: true });
    expect(machineLoad({ ...at(65_000), hot: true, cpus: 8, load: 1 }).diskHeat).toEqual({ celsius: 65, limit: 70, hot: false });
    expect(machineLoad({ ...at(69_000), hot: false, cpus: 8, load: 1 }).diskHeat).toEqual({ celsius: 69, limit: 70, hot: false });
    expect(machineLoad({ ...at(70_000), hot: false, cpus: 8, load: 1 }).diskHeat).toEqual({ celsius: 70, limit: 70, hot: true });
  });

  it('says nothing of a disk with no limit of its own, nor of a machine with no such sensor', () => {
    const { read, list } = sensors({ hwmon0: { name: 'nvme', temps: [[90_000], [80_000, 0]] } });
    const named = machineLoad({ read, list, cpus: 8, load: 1 });
    expect(named.cpus).toBe(8);
    expect(named).not.toHaveProperty('diskHeat');
    expect(machineLoad({ read: () => null, list: () => [], cpus: 8, load: 1 })).not.toHaveProperty('diskHeat');
  });
});

describe("an agent program's share of its machine for tests", () => {
  it('is the share of the processors each program running there gets', () => {
    expect(programWorkers({ cpus: 10, memTotal: 32 * GIB }, 1)).toBe(10);
    expect(programWorkers({ cpus: 10, memTotal: 32 * GIB }, 4)).toBe(2);
  });

  it('holds no more Vitest workers than its share of the memory keeps once the program and Vitest itself have theirs', () => {
    expect(programWorkers({ cpus: 16, memTotal: 12 * GIB }, 2)).toBe(4);
    /* Four programs on a machine of 12.5 GB, as on the one where the system killed a program. */
    expect(programWorkers({ cpus: 10, memTotal: 12.5e9 }, 4)).toBe(1);
  });

  it('is one worker at least', () => {
    expect(programWorkers({ cpus: 4, memTotal: 8 * GIB }, 20)).toBe(1);
    expect(programWorkers({ cpus: 1, memTotal: 0 }, 1)).toBe(1);
  });
});
