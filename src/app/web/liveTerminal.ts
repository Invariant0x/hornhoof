import { request } from "../../slices/providers/ui/web";
import { backend } from "./route";
import { createSendLive } from "../../slices/terminals/ui/web";

/** The live terminal reaches a machine through the provider client of this host. */
export const sendLive = createSendLive({ backend, request });
