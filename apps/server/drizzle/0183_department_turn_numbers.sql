ALTER TABLE "turns" DROP CONSTRAINT "turns_company_number";--> statement-breakpoint
ALTER TABLE "turns" ADD CONSTRAINT "turns_department_number" UNIQUE("company_id","department_id","number");