import platform from "../../platform/core/said.json";
import { learn, type Said } from "../../platform/web/said";

// The server's sentences in people's languages: each slice's own beside its contract, the platform's in core.
const slices = import.meta.glob<Said>("../../slices/**/contract/said.json", { eager: true, import: "default" });
for (const words of [platform, ...Object.values(slices)]) learn(words);
