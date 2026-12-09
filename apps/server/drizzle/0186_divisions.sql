CREATE TABLE "division_links" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"company_id" uuid NOT NULL,
	"pipeline_id" uuid NOT NULL,
	"from_stage_id" uuid NOT NULL,
	"to_stage_id" uuid NOT NULL,
	"kind" text NOT NULL,
	CONSTRAINT "division_links_once" UNIQUE("from_stage_id","to_stage_id","kind"),
	CONSTRAINT "division_links_kind" CHECK ("division_links"."kind" IN ('next', 'return')),
	CONSTRAINT "division_links_not_to_itself" CHECK ("division_links"."from_stage_id" <> "division_links"."to_stage_id")
);
--> statement-breakpoint
CREATE TABLE "division_pipelines" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"company_id" uuid NOT NULL,
	"division_id" uuid NOT NULL,
	"name" text NOT NULL,
	"is_default" boolean DEFAULT false NOT NULL,
	"position" integer DEFAULT 0 NOT NULL,
	"archived_at" timestamp with time zone,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "division_pipelines_company_id" UNIQUE("company_id","id")
);
--> statement-breakpoint
CREATE TABLE "division_stages" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"company_id" uuid NOT NULL,
	"pipeline_id" uuid NOT NULL,
	"department_id" uuid NOT NULL,
	"name" text NOT NULL,
	"position" integer DEFAULT 0 NOT NULL,
	CONSTRAINT "division_stages_pipeline_stage" UNIQUE("pipeline_id","id"),
	CONSTRAINT "division_stages_company_id" UNIQUE("company_id","id")
);
--> statement-breakpoint
CREATE TABLE "divisions" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"company_id" uuid NOT NULL,
	"name" text NOT NULL,
	"about" text DEFAULT '' NOT NULL,
	"template_key" text,
	"owner_person_id" uuid,
	"position" integer DEFAULT 0 NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"removed_at" timestamp with time zone,
	CONSTRAINT "divisions_company_id" UNIQUE("company_id","id")
);
--> statement-breakpoint
ALTER TABLE "agents" ADD COLUMN "division_id" uuid;--> statement-breakpoint
ALTER TABLE "departments" ADD COLUMN "division_id" uuid;--> statement-breakpoint
ALTER TABLE "tasks" ADD COLUMN "division_id" uuid;--> statement-breakpoint
ALTER TABLE "tasks" ADD COLUMN "division_stage_id" uuid;--> statement-breakpoint
ALTER TABLE "division_links" ADD CONSTRAINT "division_links_company_id_companies_id_fk" FOREIGN KEY ("company_id") REFERENCES "public"."companies"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "division_links" ADD CONSTRAINT "division_links_pipeline" FOREIGN KEY ("company_id","pipeline_id") REFERENCES "public"."division_pipelines"("company_id","id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "division_links" ADD CONSTRAINT "division_links_from" FOREIGN KEY ("pipeline_id","from_stage_id") REFERENCES "public"."division_stages"("pipeline_id","id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "division_links" ADD CONSTRAINT "division_links_to" FOREIGN KEY ("pipeline_id","to_stage_id") REFERENCES "public"."division_stages"("pipeline_id","id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "division_pipelines" ADD CONSTRAINT "division_pipelines_company_id_companies_id_fk" FOREIGN KEY ("company_id") REFERENCES "public"."companies"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "division_pipelines" ADD CONSTRAINT "division_pipelines_division" FOREIGN KEY ("company_id","division_id") REFERENCES "public"."divisions"("company_id","id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "division_stages" ADD CONSTRAINT "division_stages_company_id_companies_id_fk" FOREIGN KEY ("company_id") REFERENCES "public"."companies"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "division_stages" ADD CONSTRAINT "division_stages_pipeline" FOREIGN KEY ("company_id","pipeline_id") REFERENCES "public"."division_pipelines"("company_id","id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "division_stages" ADD CONSTRAINT "division_stages_department" FOREIGN KEY ("company_id","department_id") REFERENCES "public"."departments"("company_id","id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "divisions" ADD CONSTRAINT "divisions_company_id_companies_id_fk" FOREIGN KEY ("company_id") REFERENCES "public"."companies"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "divisions" ADD CONSTRAINT "divisions_owner_person_id_people_id_fk" FOREIGN KEY ("owner_person_id") REFERENCES "public"."people"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "division_links_pipeline_id" ON "division_links" USING btree ("pipeline_id");--> statement-breakpoint
CREATE INDEX "division_pipelines_division_id" ON "division_pipelines" USING btree ("division_id");--> statement-breakpoint
CREATE UNIQUE INDEX "division_pipelines_default" ON "division_pipelines" USING btree ("division_id") WHERE "division_pipelines"."is_default" AND "division_pipelines"."archived_at" IS NULL;--> statement-breakpoint
CREATE INDEX "division_stages_pipeline_id" ON "division_stages" USING btree ("pipeline_id");--> statement-breakpoint
CREATE INDEX "division_stages_department_id" ON "division_stages" USING btree ("department_id");--> statement-breakpoint
CREATE INDEX "divisions_owner_person_id" ON "divisions" USING btree ("owner_person_id");--> statement-breakpoint
ALTER TABLE "agents" ADD CONSTRAINT "agents_division" FOREIGN KEY ("company_id","division_id") REFERENCES "public"."divisions"("company_id","id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "departments" ADD CONSTRAINT "departments_division" FOREIGN KEY ("company_id","division_id") REFERENCES "public"."divisions"("company_id","id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "tasks" ADD CONSTRAINT "tasks_division" FOREIGN KEY ("company_id","division_id") REFERENCES "public"."divisions"("company_id","id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "tasks" ADD CONSTRAINT "tasks_division_stage" FOREIGN KEY ("company_id","division_stage_id") REFERENCES "public"."division_stages"("company_id","id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
CREATE UNIQUE INDEX "agents_one_manager" ON "agents" USING btree ("division_id") WHERE kind = 'manager' AND removed_at IS NULL;--> statement-breakpoint
CREATE INDEX "departments_division_id" ON "departments" USING btree ("division_id");--> statement-breakpoint
CREATE INDEX "tasks_division_id" ON "tasks" USING btree ("division_id");--> statement-breakpoint
CREATE INDEX "tasks_division_stage_id" ON "tasks" USING btree ("division_stage_id");--> statement-breakpoint
ALTER TABLE "agents" ADD CONSTRAINT "agents_manager_of_division" CHECK ((kind = 'manager') = (division_id IS NOT NULL) AND (kind <> 'manager' OR department_id IS NULL));--> statement-breakpoint
ALTER TABLE "departments" ADD CONSTRAINT "departments_product_in_no_division" CHECK ("departments"."parent_id" IS NULL OR "departments"."division_id" IS NULL);--> statement-breakpoint
ALTER TABLE "tasks" ADD CONSTRAINT "tasks_division_or_department" CHECK ("tasks"."division_id" IS NULL OR "tasks"."department_id" IS NULL);--> statement-breakpoint
ALTER TABLE "tasks" ADD CONSTRAINT "tasks_division_stage_of_department" CHECK ("tasks"."division_stage_id" IS NULL OR "tasks"."department_id" IS NOT NULL);