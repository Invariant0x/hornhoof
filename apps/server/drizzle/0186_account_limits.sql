CREATE TABLE "plan_account_limits" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"company_id" uuid NOT NULL,
	"subscription_id" uuid NOT NULL,
	"account_key" text NOT NULL,
	"limits" jsonb,
	"limits_updated_at" timestamp with time zone,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "plan_account_limits_key" UNIQUE("subscription_id","account_key")
);
--> statement-breakpoint
ALTER TABLE "nodes" ADD COLUMN "account_key" text;--> statement-breakpoint
ALTER TABLE "plan_account_limits" ADD CONSTRAINT "plan_account_limits_company_id_companies_id_fk" FOREIGN KEY ("company_id") REFERENCES "public"."companies"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "plan_account_limits" ADD CONSTRAINT "plan_account_limits_subscription_id_subscriptions_id_fk" FOREIGN KEY ("subscription_id") REFERENCES "public"."subscriptions"("id") ON DELETE no action ON UPDATE no action;