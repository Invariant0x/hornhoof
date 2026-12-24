type PlannedDraft = { name: string; purpose: string; leadId?: string; reuse: true };

/**
 * The departments of the approved plan, one each and no orders: `reuse` answers with the one that exists and writes
 * nothing, so a second approval adds none and a lead changed by hand stays. A stale revision is read again and tried
 * once. Every department is tried; the first failure is thrown after.
 */
export async function createPlanDepartments(
  planned: readonly { name: string; purpose: string; leadId?: string }[],
  ports: { fetch(): Promise<{ revision: number }>; create(revision: number, department: PlannedDraft): Promise<unknown> },
): Promise<void> {
  let failure: { error: unknown } | undefined;
  for (const { name, purpose, leadId } of planned) {
    const draft: PlannedDraft = { name, purpose, ...(leadId ? { leadId } : {}), reuse: true };
    const attempt = async () => ports.create((await ports.fetch()).revision, draft);
    try {
      await attempt().catch((error: unknown) => {
        if ((error as { code?: string } | null)?.code !== "revision_conflict") throw error;
        return attempt();
      });
    } catch (error) {
      failure ??= { error };
    }
  }
  if (failure) throw failure.error;
}
