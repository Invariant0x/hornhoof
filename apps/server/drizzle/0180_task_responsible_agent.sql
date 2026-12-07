ALTER TABLE "tasks" ADD COLUMN "responsible_agent_id" uuid;--> statement-breakpoint
ALTER TABLE "tasks" ADD CONSTRAINT "tasks_responsible_agent_id_agents_id_fk" FOREIGN KEY ("responsible_agent_id") REFERENCES "public"."agents"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "tasks" ADD CONSTRAINT "tasks_one_responsible" CHECK ("tasks"."responsible_person_id" IS NULL OR "tasks"."responsible_agent_id" IS NULL);
