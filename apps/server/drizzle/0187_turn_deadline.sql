ALTER TABLE "departments" ADD COLUMN "turn_max_hours" integer;--> statement-breakpoint
ALTER TABLE "turns" ADD COLUMN "deadline_task_id" uuid;--> statement-breakpoint
ALTER TABLE "turns" ADD COLUMN "deadline_ci" jsonb;--> statement-breakpoint
ALTER TABLE "turns" ADD CONSTRAINT "turns_deadline_task_id_tasks_id_fk" FOREIGN KEY ("deadline_task_id") REFERENCES "public"."tasks"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "departments" ADD CONSTRAINT "departments_turn_max_hours" CHECK ("departments"."turn_max_hours" is null or "departments"."turn_max_hours" between 12 and 336);
