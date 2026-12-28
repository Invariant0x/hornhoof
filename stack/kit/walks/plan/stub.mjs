// The officer's answers to the two letters of the walk; every request is kept, so the walk can ask what the model got.
import { writeFileSync } from "node:fs";
let n = 0;
const block = (value) => ({ text: "```json\n" + JSON.stringify(value) + "\n```" });
export default (said, body) => {
  writeFileSync(`/tmp/model-${++n}.json`, body);
  console.log("said:", JSON.stringify(said.slice(-300)));
  if (/(^|\n)Start the plan\s*(\n|$)/.test(said)) return block({ approve: true });
  if (said.includes("MAKE-PLAN")) return block({ title: "Brief summary", result: "A summary is ready", branches: [{ title: "Summary", reason: "The brief is to be retold", tasks: [{ title: "Retell the brief", detail: "PLAN-TASK: retell the brief and the page https://example.org/brief", role: "Developer" }] }] });
};
