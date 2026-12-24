import { request } from "../../slices/shared/providers/ui/web";
import { backend } from "./route";
import { createSendLive } from "../../slices/shared/terminals/ui/web";

/** The live terminal reaches a machine through the provider client of this host. */
export const sendLive = createSendLive({ backend, request });
