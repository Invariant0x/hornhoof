import type { DiskReport, MachineReplicas } from '@hornhoof/protocol';
import { fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { LanguageProvider } from '../src/i18n';
import { Machines } from '../src/screens/Machines';
import { MACHINES, ME, mockApi, SUBS } from './api-mock';

const GB = 1_000_000_000;
/* A made-up Mac's disk: 120 GB free of 460, Hornhoof's 113 GB by part, and Docker's own disk inside its virtual machine. The
   nodes' own folders, 19 GB of working copies, recordings and check temp files, are inside the 30 GB of volumes. */
const DISK: DiskReport = {
  total: 460 * GB,
  free: 120 * GB,
  threshold: 50 * GB,
  docker: { total: 200 * GB, free: 85 * GB, threshold: 20 * GB },
  parts: { images: 60 * GB, containers: 3 * GB, volumes: 30 * GB, buildCache: 20 * GB, workingCopies: 12 * GB, recordings: 2 * GB, checkTemp: 5 * GB },
  low: null,
  cleaned: [],
};
const LOW: DiskReport = { ...DISK, free: 40 * GB, low: { since: '2026-11-20T10:00:00.000Z' } };

/* Two copies of company databases on the machine, inside Docker's volumes; the server names the one company it serves. */
const REPLICAS: MachineReplicas = { count: 2, bytes: 14 * GB, companies: [{ name: 'Acme Robotics', bytes: 14 * GB }] };

type Folders = { plan: string | null; bytes: number }[];
const withDisk = (disk: DiskReport | undefined, replicas?: MachineReplicas, folders?: Folders, copyNames?: Record<string, string>) =>
  mockApi({
    'GET /api/subscriptions': [200, { subscriptions: SUBS }],
    'GET /api/machines': [200, { machines: [{ ...MACHINES[0]!, load: { ...MACHINES[0]!.load!, ...(disk ? { disk } : {}) }, ...(replicas ? { replicas } : {}), ...(folders ? { folders } : {}), ...(copyNames ? { copyNames } : {}) }], builtin: null }],
  });
/* The working copies of the laptop's two plans' nodes, 12 GB together, and of its own node, which has none. */
const FOLDERS: Folders = [{ plan: 's-codex', bytes: 8 * GB }, { plan: 's-claude', bytes: 4 * GB }, { plan: null, bytes: 0 }];

async function laptop() {
  await screen.findByRole('table');
  fireEvent.click(screen.getByRole('button', { name: /^(Open the card of |Открыть карточку )dev-laptop$/ }));
  const card = screen.getByRole('article', { name: 'dev-laptop' });
  fireEvent.click(within(card).getByRole('tab', { name: /^(Resources|Ресурсы)(, |$)/ }));
  return card;
}
const partOf = (card: HTMLElement, title: string) => within(card).getByRole('region', { name: title });
/* The parts' rows, each its name and its size: the rows of what Hornhoof takes in all and of everything else follow them. */
const shares = (part: HTMLElement) => [...part.querySelectorAll('.cb-part')].map(value => value.closest('dd')!);
const rows = (part: HTMLElement) => shares(part).map(value => `${value.previousElementSibling!.textContent}${value.textContent}`);
const bar = (value: Element) => value.querySelector('.cb-bar i')?.getAttribute('style');
const fact = (part: HTMLElement, label: string) => within(part).getByText(label, { selector: 'dt' }).nextElementSibling?.textContent;

afterEach(() => localStorage.clear());

describe("a machine's disk on its card", () => {
  it("shows what Hornhoof takes by part, all of it together, counting the nodes' folders once in the volumes, everything else and Docker's own disk", async () => {
    withDisk(DISK);
    render(<Machines me={ME} />);
    const disk = partOf(await laptop(), 'Disk by part');
    /* Largest first, each bar on the scale of the whole disk. */
    expect(rows(disk)).toEqual(['Images60 GB', 'Volumes30 GB', 'Build cache20 GB', 'Working copies, in the volumes12 GB', 'Check temp files, in the volumes5 GB', 'Containers3 GB', 'Terminal recordings, in the volumes2 GB']);
    expect(shares(disk).map(bar)).toEqual(['13', '7', '4', '3', '1', '1', '0'].map(share => `inline-size: ${share}%;`));
    expect(fact(disk, 'Hornhoof in all')).toBe('113 GB');
    expect(fact(disk, 'Everything else')).toBe('227 GB');
    expect(within(disk).getByText("Docker's own disk: 85 GB free of 200 GB")).toBeInTheDocument();
  });

  it('says the same in Russian', async () => {
    localStorage.setItem('hh-lang', 'ru');
    withDisk(DISK);
    render(<LanguageProvider><Machines me={ME} /></LanguageProvider>);
    const disk = partOf(await laptop(), 'Диск по частям');
    expect(rows(disk)).toEqual(['Образы60 ГБ', 'Тома30 ГБ', 'Кэш сборки20 ГБ', 'Рабочие копии, в томах12 ГБ', 'Временные файлы проверок, в томах5 ГБ', 'Контейнеры3 ГБ', 'Записи терминалов, в томах2 ГБ']);
    expect(fact(disk, 'Hornhoof всего')).toBe('113 ГБ');
    expect(fact(disk, 'Все остальное')).toBe('227 ГБ');
    expect(within(disk).getByText('Свой диск Docker: свободно 85 ГБ из 200 ГБ')).toBeInTheDocument();
  });

  it("shows the copies of company databases as a part of its own, the companies named, and counts them once, in the volumes", async () => {
    withDisk(DISK, REPLICAS);
    render(<Machines me={ME} />);
    const disk = partOf(await laptop(), 'Disk by part');
    expect(rows(disk)).toEqual(['Images60 GB', 'Volumes30 GB', 'Build cache20 GB', 'Company database copies, in the volumes: 2 (Acme Robotics)14 GB', 'Working copies, in the volumes12 GB', 'Check temp files, in the volumes5 GB', 'Containers3 GB', 'Terminal recordings, in the volumes2 GB']);
    const copies = shares(disk)[3]!;
    expect(bar(copies)).toBe('inline-size: 3%;');
    expect([...copies.previousElementSibling!.querySelectorAll('bdi')].map(name => name.textContent)).toEqual(['Acme Robotics']);
    expect(fact(disk, 'Hornhoof in all')).toBe('113 GB');
  });

  it("shows the employees' working folders of each node as a row of its own, named by its plan, the biggest first, in the volumes", async () => {
    withDisk(DISK, undefined, FOLDERS);
    render(<Machines me={ME} />);
    const disk = partOf(await laptop(), 'Disk by part');
    expect(rows(disk)).toEqual([
      'Images60 GB', 'Volumes30 GB', 'Build cache20 GB', "Employees' working folders on Codex, in the volumes8 GB", 'Check temp files, in the volumes5 GB',
      "Employees' working folders on Claude, in the volumes4 GB", 'Containers3 GB', 'Terminal recordings, in the volumes2 GB', "Employees' working folders on the machine's own node, in the volumes0 GB",
    ]);
    expect([...disk.querySelectorAll('dt bdi')].map(name => name.textContent)).toEqual(['Codex', 'Claude']);
    /* A name with a plan's name in it is one piece of its row, so its words never stand apart in columns. */
    expect([...disk.querySelectorAll('dt')].filter(name => name.childNodes.length !== 1)).toEqual([]);
    expect(bar(shares(disk)[3]!)).toBe('inline-size: 2%;');
    expect(fact(disk, 'Hornhoof in all')).toBe('113 GB');
  });

  it("says each node's working folders in Russian", async () => {
    localStorage.setItem('hh-lang', 'ru');
    withDisk(DISK, undefined, FOLDERS);
    render(<LanguageProvider><Machines me={ME} /></LanguageProvider>);
    const disk = partOf(await laptop(), 'Диск по частям');
    expect(rows(disk)).toEqual([
      'Образы60 ГБ', 'Тома30 ГБ', 'Кэш сборки20 ГБ', 'Рабочие папки сотрудников на Codex, в томах8 ГБ', 'Временные файлы проверок, в томах5 ГБ',
      'Рабочие папки сотрудников на Claude, в томах4 ГБ', 'Контейнеры3 ГБ', 'Записи терминалов, в томах2 ГБ', 'Рабочие папки сотрудников на собственной ноде машины, в томах0 ГБ',
    ]);
  });

  it('says the copies in Russian, and says none when the machine holds none', async () => {
    localStorage.setItem('hh-lang', 'ru');
    withDisk(DISK, { count: 0, bytes: 0, companies: [] });
    render(<LanguageProvider><Machines me={ME} /></LanguageProvider>);
    const disk = partOf(await laptop(), 'Диск по частям');
    expect(rows(disk)).toContain('Копии баз компаний, в томах: 00 ГБ');
  });

  it("leaves out what the node could not measure, and Docker's own disk where Docker has none", async () => {
    withDisk({ total: DISK.total, free: DISK.free, threshold: DISK.threshold, parts: { workingCopies: 12 * GB }, low: null, cleaned: [] });
    render(<Machines me={ME} />);
    const disk = partOf(await laptop(), 'Disk by part');
    expect(rows(disk)).toEqual(['Working copies12 GB']);
    expect(fact(disk, 'Hornhoof in all')).toBe('12 GB');
    expect(within(disk).queryByText(/^Docker's own disk/)).not.toBeInTheDocument();
  });

  it('lists the largest working copies with their employee and task on the machine card in English and Russian, in decimal GB', async () => {
    const bruno = '00000000-0000-4000-8000-0000000000a1';
    const stray = '00000000-0000-4000-8000-0000000000b2';
    const withCopies = {
      ...DISK,
      copies: [
        { agent: bruno, path: 'shop-204', task: 204, bytes: 21 * GB },
        { agent: bruno, path: 'shop', task: null, bytes: 6.4 * GB },
        { agent: stray, path: 'lab-91', task: 91, bytes: 1.5 * GB },
      ],
    } as DiskReport;
    withDisk(withCopies, undefined, undefined, { [bruno]: 'Bruno' });
    const view = render(<Machines me={ME} />);
    const disk = partOf(await laptop(), 'Disk by part');
    const copies = within(disk).getByRole('list', { name: 'Largest working copies' });
    expect(within(copies).getAllByRole('listitem').map(row => row.textContent)).toEqual([
      'Bruno, task #204 (shop-204)21 GB',
      'Bruno (shop)6.4 GB',
      `${stray}, task #91 (lab-91)1.5 GB`,
    ]);
    view.unmount();

    localStorage.setItem('hh-lang', 'ru');
    withDisk(withCopies, undefined, undefined, { [bruno]: 'Bruno' });
    render(<LanguageProvider><Machines me={ME} /></LanguageProvider>);
    const diskRu = partOf(await laptop(), 'Диск по частям');
    const copiesRu = within(diskRu).getByRole('list', { name: 'Самые большие рабочие копии' });
    expect(within(copiesRu).getAllByRole('listitem').map(row => row.textContent)).toEqual([
      'Bruno, задача #204 (shop-204)21 ГБ',
      'Bruno (shop)6,4 ГБ',
      `${stray}, задача #91 (lab-91)1,5 ГБ`,
    ]);
  });

  it('shows no such part for a node too old to say it', async () => {
    withDisk(undefined);
    render(<Machines me={ME} />);
    const mac = await laptop();
    expect(within(mac).queryByRole('heading', { name: 'Disk by part' })).not.toBeInTheDocument();
  });

  it('says the machine takes no new checks or builds while it is short of space, and says nothing once it has room', async () => {
    withDisk(LOW);
    render(<Machines me={ME} />);
    const mac = await laptop();
    const disk = partOf(mac, 'Disk by part');
    expect(within(disk).getByRole('status')).toHaveTextContent(/^Short of disk space since .+: it takes no new checks or builds until space is back\. Its turns go on\.$/);
    const mark = within(mac).getByText('Low on disk', { selector: '.badge' });
    expect(mark.getAttribute('title')).toMatch(/^Short of disk space since /);
    /* In the machine's row too, which the open card stands under. */
    expect(screen.getAllByText('Low on disk', { selector: '.badge' })).toHaveLength(2);
  });

  it('says nothing of a shortage while the machine has room', async () => {
    withDisk(DISK);
    render(<Machines me={ME} />);
    const disk = partOf(await laptop(), 'Disk by part');
    expect(within(disk).queryByRole('status')).not.toBeInTheDocument();
    expect(screen.queryByText('Low on disk', { selector: '.badge' })).not.toBeInTheDocument();
  });
});
