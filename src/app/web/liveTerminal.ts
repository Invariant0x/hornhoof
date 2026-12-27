import { backend } from "./route";
import { createSendLive } from "../../slices/shared/terminals/ui/web";

/** The live terminal reaches a machine through the provider API of its installation. */
export const sendLive = createSendLive(backend);
