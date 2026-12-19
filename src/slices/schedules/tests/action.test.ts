import { expect, test } from "vitest";
import { parseScheduleAction, scheduleToolPrompt } from "../ui/web/action";

// The slice reads the agent's JSON; text hygiene is the host's and arrives as a parameter.
const guards = {
  plain: (text: string) => text.replace(/\r\n?/g, "\n").trim(),
  sensitive: (text: string) => /password[:=]|bearer |api_key=/i.test(text),
};
const read = (raw: string) => parseScheduleAction(raw, guards);

test("leaves plain text untouched and rejects extra keys or secrets on schedule proposals", () => {
  expect(read("I can check the build every 15 minutes.")).toEqual({ matched: false });
  expect(
    read(JSON.stringify({ action: "schedule", order: "Check builds", minutes: 15 })),
  ).toEqual({ matched: true, ok: true, order: "Check builds", minutes: 15 });
  expect(
    read(
      JSON.stringify({ action: "schedule", order: "Daily summary", at: "09:30", timeZone: "UTC" }),
    ),
  ).toEqual({ matched: true, ok: true, order: "Daily summary", at: "09:30", timeZone: "UTC" });
  // Disallow cross-agent targeting inside self-schedule JSON
  expect(
    read(
      JSON.stringify({
        action: "schedule",
        order: "Check builds",
        minutes: 15,
        targetAgentId: "watcher",
      }),
    ),
  ).toEqual({ matched: true, ok: false });
  expect(
    read(
      JSON.stringify({ action: "schedule", order: "password: secret", minutes: 15 }),
    ),
  ).toEqual({ matched: true, ok: false });
  expect(scheduleToolPrompt("en")).toContain('"action":"schedule"');
});
