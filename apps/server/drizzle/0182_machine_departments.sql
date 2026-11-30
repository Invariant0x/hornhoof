CREATE TABLE "machine_departments" (
	"machine_id" uuid NOT NULL,
	"department_id" uuid NOT NULL,
	"company_id" uuid NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "machine_departments_machine_id_department_id_pk" PRIMARY KEY("machine_id","department_id")
);
--> statement-breakpoint
ALTER TABLE "machine_departments" ADD CONSTRAINT "machine_departments_machine_id_machines_id_fk" FOREIGN KEY ("machine_id") REFERENCES "public"."machines"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "machine_departments" ADD CONSTRAINT "machine_departments_department_id_departments_id_fk" FOREIGN KEY ("department_id") REFERENCES "public"."departments"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "machine_departments" ADD CONSTRAINT "machine_departments_company_id_companies_id_fk" FOREIGN KEY ("company_id") REFERENCES "public"."companies"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "machine_departments_department" ON "machine_departments" USING btree ("department_id");