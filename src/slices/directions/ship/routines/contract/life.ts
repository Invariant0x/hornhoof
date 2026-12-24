import type { LifePerson, LifeSnapshot } from "@contract";

export type WardrobeStyle = "tailored" | "field" | "minimal" | "accent";

export type MemoryEntry = {
  id: string;
  at: number;
  kind: "decision" | "relation" | "life" | "milestone";
  key: string;
  title?: string;
  goal?: string;
  with?: string[];
  level?: number;
};

export type PersonBiography = {
  origin: string;
  motivation: string;
  temperament: string;
  wardrobeStyle: WardrobeStyle;
  joinedAt: number;
  memory: MemoryEntry[];
};

export type XpAward = {
  id: string;
  at: number;
  xp: number;
  poolXp: number;
  reason: "task_lead" | "task_support" | "task_coauthor" | "subgoal_completed";
  difficulty: "routine" | "standard" | "medium" | "high" | "milestone";
  difficultyLevel?: number;
  taskId?: string;
  taskTitle?: string;
  goalId?: string;
  goalTitle?: string;
  participants: string[];
  capped: boolean;
};

export type PersonProgress = {
  level: number;
  tier: number;
  xp: number;
  acceptedTasks: number;
  levelFloorXp: number;
  nextLevelXp?: number;
  xpInLevel: number;
  xpToNext?: number;
  history: XpAward[];
};

export type LifePersonWithProfile = LifePerson & {
  biography?: PersonBiography;
  progress?: PersonProgress;
};

export type LifeSnapshotWithProfiles = Omit<LifeSnapshot, "people"> & {
  people: LifePersonWithProfile[];
};
