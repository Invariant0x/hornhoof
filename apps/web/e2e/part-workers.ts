/* A part of a test run gets a share of its machine's cores, which its node names in HH_PART_CORES. On its own Playwright
   takes half of all the machine's cores, so one browser part held all 16 of a machine and heated its disk (#2291): a config
   takes half of the part's share instead, at least one and at most the count it names for itself. Outside a part, the count
   it names, else Playwright's own. */
export function partWorkers(most?: number): number | undefined {
  const named = process.env.HH_PART_CORES?.trim();
  if (!named) return most;
  /* A part whose cores are named in some other way than a whole count takes the least, not Playwright's half of the
     machine. The node names no more than the machine has. */
  const cores = /^[1-9][0-9]{0,5}$/.test(named) ? Number(named) : 1;
  const half = Math.max(1, Math.floor(cores / 2));
  return most === undefined ? half : Math.min(most, half);
}
