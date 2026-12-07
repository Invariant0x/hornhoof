ALTER TABLE "jobs" ADD COLUMN "waits_for_machine" timestamp with time zone;--> statement-breakpoint
ALTER TABLE "nodes" ADD COLUMN "container_since" timestamp with time zone;--> statement-breakpoint
ALTER TABLE "one_shot_calls" ADD COLUMN "branch" text;--> statement-breakpoint
ALTER TABLE "one_shot_calls" ADD COLUMN "read" boolean DEFAULT false NOT NULL;--> statement-breakpoint
CREATE INDEX "jobs_calls_waiting_for_machine" ON "jobs" USING btree ("waits_for_machine") WHERE "jobs"."waits_for_machine" is not null;