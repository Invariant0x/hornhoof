-- A plan's turn limit counts the turns of one department on a machine now, not of the whole plan: every plan starts again
-- at 4 for each department, and the range goes back to 1..5. A database where the range was widened by hand to 1..16 under
-- the same name takes this as well as one at 1..5.
ALTER TABLE "subscriptions" DROP CONSTRAINT IF EXISTS "subscriptions_turn_limit_range";--> statement-breakpoint
UPDATE "subscriptions" SET "turn_limit" = 4;--> statement-breakpoint
ALTER TABLE "subscriptions" ADD CONSTRAINT "subscriptions_turn_limit_range" CHECK ("subscriptions"."turn_limit" between 1 and 5);