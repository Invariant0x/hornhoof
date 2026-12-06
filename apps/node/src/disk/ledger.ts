import type { Admission, DiskWeight } from '@hornhoof/protocol';

export const DISK_LEDGER_FILE = 'disk-ledger.json';

export type LedgerEntry = { id: string; installation: string; companyId: string | null; kind: string; bytes: number; weight: DiskWeight; at: string; leaseUntil: string };
export type LedgerState = { limitBytes: number; hostReserveBytes: number | null; entries: LedgerEntry[]; held: Record<DiskWeight, string[]> };
export type Book = { limitBytes: number; hostReserveBytes: number | null; reservedBytes: number; held: string[] };
export type Ask = Omit<LedgerEntry, 'id' | 'at' | 'leaseUntil'>;
type Options = { dir: string; now?: () => Date; leaseMs?: number; staleLockMs?: number; waitMs?: number; log?: (line: string) => void };

export class DiskLedger {
  constructor(private readonly options: Options) {}

  read(): Promise<LedgerState> {
    throw new Error(`Not written yet: ${this.options.dir}`);
  }

  allocate(_ask: Ask, _admit: (book: Book, bytes: number) => Admission | Promise<Admission>): Promise<{ id: string | null; admission: Admission }> {
    throw new Error('Not written yet.');
  }

  release(_id: string): Promise<void> {
    throw new Error('Not written yet.');
  }

  renew(_id: string): Promise<boolean> {
    throw new Error('Not written yet.');
  }

  setBudget(_limitBytes: number, _hostReserveBytes: number | null): Promise<void> {
    throw new Error('Not written yet.');
  }
}
